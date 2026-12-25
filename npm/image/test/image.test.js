/* oxlint-disable no-await-in-loop -- one call at a time makes failures easy to place */
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";
import { crc32, deflateSync } from "node:zlib";

// Self-reference through package.json "exports", like a real consumer.
import { convert, detectFormat, dispose, formats, optimize, version } from "@rupamotion/image";
import { createApi } from "../api.js";

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

test("detects formats from bytes", async () => {
  assert.equal(await detectFormat(PNG), "png");
  assert.equal(await detectFormat(PNG.buffer), "png");
  assert.equal(await detectFormat(new Uint8Array([1, 2, 3])), null);
});

test("rejects non-byte input", async () => {
  await assert.rejects(detectFormat("not bytes"), TypeError);
  await assert.rejects(detectFormat(null), TypeError);
  await assert.rejects(detectFormat([1, 2, 3]), TypeError);
});

test("accepts shared buffers, views and buffers from other realms", async () => {
  const shared = new SharedArrayBuffer(PNG.length);
  new Uint8Array(shared).set(PNG);
  assert.equal(await detectFormat(shared), "png");
  assert.equal(await detectFormat(new DataView(PNG.buffer)), "png");
  const foreign = runInNewContext(`new Uint8Array([${PNG}])`);
  assert.ok(!(foreign instanceof Uint8Array));
  assert.equal(await detectFormat(foreign), "png");
  assert.equal(await detectFormat(foreign.buffer), "png");
});

const PPM = new TextEncoder().encode("P6\n2 1\n255\n");
const PIXELS = new Uint8Array([1, 2, 3, 250, 251, 252]);
const IMAGE = new Uint8Array([...PPM, ...PIXELS]);

test("converts between formats and back", async () => {
  const qoi = await convert(IMAGE, "qoi");
  assert.equal(await detectFormat(qoi), "qoi");
  const tga = await convert(qoi, "tga");
  const back = await convert(tga, "pnm", { from: "tga" });
  assert.deepEqual(back, IMAGE);
});

test("rejects unsupported and damaged input with an Error", async () => {
  await assert.rejects(convert(IMAGE, "gif"), /writing GIF is not supported/);
  await assert.rejects(
    convert(new TextEncoder().encode("GIF89a\x01\x00\x01\x00"), "qoi"),
    /reading GIF is not supported/,
  );
  await assert.rejects(
    convert(new Uint8Array([0x52, 0x49, 0x46, 0x46, 0, 0, 0, 0, 0x57, 0x45, 0x42, 0x50]), "qoi"),
    Error,
  );
  await assert.rejects(convert(new Uint8Array([0xff, 0xd8, 0xff]), "qoi"), Error);
  await assert.rejects(convert(new Uint8Array([1, 2, 3]), "qoi"), /unknown image format/);
  await assert.rejects(convert(PPM, "qoi"), Error);
  await assert.rejects(convert(IMAGE, "nope"), /unknown format/);
});

test("writes and optimizes PNG losslessly", async () => {
  const png = await convert(IMAGE, "png", { effort: "max" });
  assert.equal(await detectFormat(png), "png");
  const again = await optimize(png);
  assert.ok(again.length <= png.length);
  assert.deepEqual(await convert(again, "pnm"), IMAGE);
  await assert.rejects(optimize(IMAGE), /optimizing Netpbm is not supported yet/);
  for (const effort of ["extreme", "MAX", 3]) {
    const expected = { name: "TypeError", message: /unknown effort/ };
    await assert.rejects(optimize(png, { effort }), expected);
    await assert.rejects(convert(IMAGE, "png", { effort }), expected);
  }
});

test("lossy mode makes many-color PNGs smaller and validates options", async () => {
  // A 96×96 gradient with grain, like a photograph: thousands of colors that
  // no filter predicts, so a palette pays off.
  const size = 96;
  const header = new TextEncoder().encode(`P6\n${size} ${size}\n255\n`);
  const pixels = new Uint8Array(size * size * 3);
  let seed = 7;
  const grain = () => {
    seed = (seed * 1103515245 + 12345) >>> 0;
    return (seed >>> 24) % 12;
  };
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const i = (y * size + x) * 3;
      pixels.set([x * 2 + grain(), y * 2 + grain(), ((x + y) & 127) + grain()], i);
    }
  }
  const ppm = new Uint8Array([...header, ...pixels]);
  const lossless = await convert(ppm, "png");
  const lossy = await convert(ppm, "png", { mode: "lossy", quality: 60 });
  assert.equal(await detectFormat(lossy), "png");
  assert.ok(lossy.length < lossless.length, `${lossy.length} < ${lossless.length}`);
  const again = await optimize(lossless, { quality: 60 });
  assert.ok(again.length < lossless.length);
  await assert.rejects(optimize(lossless, { mode: "lossless", quality: 50 }), TypeError);
  await assert.rejects(optimize(lossless, { mode: "fuzzy" }), TypeError);
  await assert.rejects(optimize(lossless, { quality: 101 }), RangeError);
  await assert.rejects(
    convert(ppm, "qoi", { mode: "lossy" }),
    /lossy mode applies to PNG, JPEG and WebP/,
  );
});

test("lists formats with capabilities", async () => {
  const list = await formats();
  const qoi = list.find((f) => f.id === "qoi");
  assert.deepEqual(qoi, {
    id: "qoi",
    name: "QOI",
    mime: "image/qoi",
    extensions: ["qoi"],
    decode: true,
    encode: true,
    optimize: false,
  });
  assert.equal(list.find((f) => f.id === "png").optimize, true);
  assert.equal(list.find((f) => f.id === "jpeg").encode, true);
  assert.equal(list.find((f) => f.id === "webp").optimize, true);
  assert.equal(list.find((f) => f.id === "gif").encode, false);
  list.length = 0; // callers get a copy
  assert.ok((await formats()).length > 0);
});

test("reports the core version", async () => {
  assert.match(await version(), /^\d+\.\d+\.\d+/);
});

test("null means not given", async () => {
  const png = await convert(IMAGE, "png");
  const none = { effort: null, mode: null, quality: null, maxPixels: null };
  assert.deepEqual(await convert(IMAGE, "png", null), png);
  assert.deepEqual(await convert(IMAGE, "png", { ...none, from: null }), png);
  assert.deepEqual(await optimize(png, null), await optimize(png));
  assert.deepEqual(await optimize(png, { ...none, keepMetadata: null }), await optimize(png));
  await assert.rejects(optimize(png, 80), TypeError);
});

test("maxPixels limits the input", async () => {
  const png = await convert(IMAGE, "png");
  for (const call of [
    (maxPixels) => optimize(png, { maxPixels }),
    (maxPixels) => convert(png, "png", { maxPixels }),
    (maxPixels) => convert(png, "qoi", { maxPixels }), // two modules
  ]) {
    await assert.rejects(call(1), /exceeds the pixel count limit/);
    await call(2);
    await call(Number.MAX_SAFE_INTEGER);
    for (const wrong of [0, -1, 1.5, NaN, Infinity, "9"]) {
      await assert.rejects(call(wrong), RangeError);
    }
  }
});

test("a wrong source format never gives a file of the real one", async () => {
  const png = await convert(IMAGE, "png");
  const jpeg = await convert(IMAGE, "jpeg");
  await assert.rejects(convert(png, "webp", { from: "webp" }), Error);
  await assert.rejects(convert(jpeg, "png", { from: "png" }), Error);
});

/** `png` with an ICC profile chunk, uncompressed inside its zlib stream. */
function withProfile(png, profile) {
  const zlib = deflateSync(profile);
  const data = Buffer.concat([Buffer.from("icc\0\0", "latin1"), zlib]);
  const body = Buffer.concat([Buffer.from("iCCP"), data]);
  const chunk = Buffer.alloc(8 + body.length);
  chunk.writeUInt32BE(data.length, 0);
  body.copy(chunk, 4);
  chunk.writeUInt32BE(crc32(body), 4 + body.length);
  const afterHeader = 33;
  return Buffer.concat([png.subarray(0, afterHeader), chunk, png.subarray(afterHeader)]);
}

test("color profiles pass between modules", async () => {
  const profile = Buffer.alloc(400, "color");
  profile.writeUInt32BE(profile.length, 0);
  profile.write("RGB ", 16);
  profile.write("acsp", 36);
  const png = withProfile(await convert(IMAGE, "png"), profile);
  const webp = Buffer.from(await convert(png, "webp"));
  assert.ok(webp.includes(profile), "WebP stores the profile as it is");
  const jpeg = Buffer.from(await convert(webp, "jpeg"));
  assert.ok(jpeg.includes(profile), "and so does JPEG");
  assert.deepEqual(await convert(png, "pnm"), IMAGE, "Netpbm cannot store one");
});

test("dispose frees WebAssembly memory, also with calls in progress", async () => {
  setFlagsFromString("--expose-gc");
  const gc = runInNewContext("gc");
  /** @type {WeakRef<WebAssembly.Memory>[]} */
  const memories = [];
  const { instantiate } = WebAssembly;
  WebAssembly.instantiate = async (...args) => {
    const result = await instantiate(...args);
    memories.push(new WeakRef(result.instance.exports.memory));
    return result;
  };
  try {
    dispose();
    const png = await convert(IMAGE, "png");
    assert.equal(memories.length, 2);
    await optimize(png);
    assert.equal(memories.length, 2, "loaded modules are used again");

    const running = Promise.all([convert(png, "webp"), optimize(png), convert(png, "pnm")]);
    dispose();
    await Promise.resolve();
    dispose();
    const [webp, , pnm] = await running;
    assert.deepEqual(pnm, IMAGE);

    // Those calls ended after `dispose`, and still leave nothing behind.
    for (let i = 0; i < 20 && memories.some((memory) => memory.deref()); i++) {
      await new Promise((resolve) => setTimeout(resolve, 10));
      gc();
    }
    assert.equal(memories.filter((memory) => memory.deref()).length, 0, "every memory is freed");
    assert.deepEqual(await convert(webp, "pnm"), IMAGE, "and the next call works");
  } finally {
    WebAssembly.instantiate = instantiate;
  }
});

test("a module that crashed is replaced", async () => {
  let started = 0;
  const api = createApi({
    basic: async () => [
      {
        create() {
          const id = ++started;
          let broken = false;
          return Object.assign(async () => {}, {
            detectFormat([command]) {
              if (broken) throw new Error("used after a crash");
              if (command === 1) throw new Error("reported by Rust");
              if (command === 2) {
                broken = true;
                throw new WebAssembly.RuntimeError("unreachable");
              }
              return `instance ${id}`;
            },
          });
        },
      },
      null,
    ],
  });
  const call = (command) => api.detectFormat(new Uint8Array([command]));
  assert.equal(await call(0), "instance 1");
  await assert.rejects(call(1), /reported by Rust/);
  assert.equal(await call(0), "instance 1", "an ordinary error changes nothing");
  // Calls that already hold the instance when it crashes get a new one too.
  const results = await Promise.allSettled([call(0), call(2), call(0), call(0)]);
  assert.deepEqual(
    results.map((result) => result.value ?? result.reason.cause.name),
    ["instance 1", "RuntimeError", "instance 2", "instance 2"],
  );
  assert.equal(await call(0), "instance 2");
});

test("the types list the same formats and extensions as the package", async () => {
  const types = readFileSync(new URL("../index.d.ts", import.meta.url), "utf8");
  const union = (name) => {
    const [, body] = types.match(new RegExp(`export type ${name} =([^;]+);`));
    return [...body.matchAll(/"(\w+)"/g)].map(([, value]) => value).toSorted();
  };
  const list = await formats();
  const ids = list.map((format) => format.id);
  const extensions = list.flatMap((format) => format.extensions);
  assert.deepEqual(union("Format"), ids.toSorted());
  assert.deepEqual(
    union("Extension"),
    extensions.filter((extension) => !ids.includes(extension)).toSorted(),
  );
  assert.equal(await detectFormat(await convert(IMAGE, "jpg")), "jpeg");
});

const exe = process.platform === "win32" ? "rupa-image.exe" : "rupa-image";
const target =
  process.env.CARGO_TARGET_DIR ?? fileURLToPath(new URL("../../../target", import.meta.url));
const binary = join(target, "debug", exe);
const shim = fileURLToPath(new URL("../bin/rupa-image.cjs", import.meta.url));

/** Runs the launcher against the locally built CLI. */
const runShim = (...args) =>
  spawnSync(process.execPath, [shim, ...args], {
    env: { ...process.env, RUPA_IMAGE_BINARY: binary },
    encoding: "utf8",
  });

test(
  "shim forwards arguments and exit code",
  { skip: !existsSync(binary) && "build the CLI first" },
  () => {
    const ok = runShim("--version");
    assert.equal(ok.status, 0, ok.stderr);
    assert.match(ok.stdout, /^rupa-image \d+\.\d+\.\d+/);

    const usage = runShim("explode");
    assert.equal(usage.status, 2);
  },
);

/** Runs `launch` with a copy of the launcher that sees only `packages` installed. */
function withLauncher(packages, launch) {
  const dir = mkdtempSync(join(tmpdir(), "rupa-image-launcher-"));
  try {
    const launcher = join(dir, "rupa-image.cjs");
    copyFileSync(shim, launcher);
    for (const name of packages) {
      const bin = join(dir, "node_modules/@rupamotion", name, "bin");
      mkdirSync(bin, { recursive: true });
      writeFileSync(join(bin, "rupa-image"), "not a program");
    }
    // Pretends to be glibc Linux on x64, whatever this machine is.
    const setup = join(dir, "setup.cjs");
    writeFileSync(
      setup,
      `Object.defineProperty(process, "platform", { value: "linux" });
       Object.defineProperty(process, "arch", { value: "x64" });
       process.report.getReport = () => ({ header: { glibcVersionRuntime: "2.39" } });`,
    );
    const env = { ...process.env };
    delete env.RUPA_IMAGE_BINARY;
    return launch((...args) =>
      spawnSync(process.execPath, ["--require", setup, launcher, ...args], {
        env,
        encoding: "utf8",
      }),
    );
  } finally {
    rmSync(dir, { recursive: true });
  }
}

test("launcher failures have their own exit code", () => {
  withLauncher([], (run) => {
    const result = run("--version");
    assert.equal(result.status, 127, result.stderr);
    assert.match(result.stderr, /image-linux-x64-gnu is not installed/);
  });
});

test("the launcher takes the package for the other libc when only that is there", () => {
  // The file is no program, so the error names the path that was chosen.
  withLauncher(["image-linux-x64-musl"], (run) => {
    const result = run("--version");
    assert.equal(result.status, 127, result.stderr);
    assert.match(result.stderr, /cannot run .*image-linux-x64-musl/);
  });
  withLauncher(["image-linux-x64-musl", "image-linux-x64-gnu"], (run) => {
    assert.match(run("--version").stderr, /cannot run .*image-linux-x64-gnu/);
  });
});

test(
  "the launcher forwards signals and ends the same way",
  { skip: process.platform === "win32" && "Windows has no signals to forward" },
  async () => {
    // Node stands in for the binary: it answers SIGTERM, and SIGHUP ends it.
    const script = `process.on("SIGTERM", () => process.exit(42));
      setInterval(() => {}, 1000); console.log("ready");`;
    for (const [signal, expected] of [
      ["SIGTERM", [42, null]],
      ["SIGHUP", [null, "SIGHUP"]],
    ]) {
      const child = spawn(process.execPath, [shim, "-e", script], {
        env: { ...process.env, RUPA_IMAGE_BINARY: process.execPath },
        stdio: ["ignore", "pipe", "inherit"],
      });
      await once(child.stdout, "data");
      child.kill(signal);
      assert.deepEqual(await once(child, "exit"), expected);
    }
  },
);

test("converts between formats of different modules", async () => {
  // PNG and Netpbm live in separate WebAssembly modules: pixels pass between them.
  const png = await convert(IMAGE, "png");
  assert.deepEqual(await convert(png, "pnm"), IMAGE);
  const bmp = await convert(png, "bmp");
  assert.equal(await detectFormat(bmp), "bmp");
  assert.deepEqual(await convert(bmp, "png"), await convert(IMAGE, "png"));
});

test("writes, recompresses and reads JPEG", async () => {
  const jpeg = await convert(IMAGE, "jpeg", { quality: 90 });
  assert.equal(await detectFormat(jpeg), "jpeg");
  const pnm = await convert(jpeg, "pnm");
  assert.equal(pnm.length, IMAGE.length, "same size of image");
  // Lossless optimization keeps the pixels; lossy mode makes it smaller still.
  const same = await optimize(jpeg);
  assert.ok(same.length <= jpeg.length);
  assert.deepEqual(await convert(same, "pnm"), pnm);
  const again = await optimize(jpeg, { quality: 50 });
  assert.ok(again.length <= jpeg.length);
  assert.ok((await convert(jpeg, "jpeg")).length <= jpeg.length);
});

test("writes, optimizes and reads WebP, lossless and lossy", async () => {
  const lossless = await convert(IMAGE, "webp");
  assert.equal(await detectFormat(lossless), "webp");
  assert.deepEqual(await convert(lossless, "pnm"), IMAGE);
  const again = await optimize(lossless, { effort: "max" });
  assert.ok(again.length <= lossless.length);
  assert.deepEqual(await convert(again, "pnm"), IMAGE);
  const lossy = await convert(IMAGE, "webp", { quality: 75 });
  assert.equal(await detectFormat(lossy), "webp");
  assert.equal((await convert(lossy, "pnm")).length, IMAGE.length, "same size of image");
  // From PNG, in another module, and back.
  const png = await convert(IMAGE, "png");
  assert.deepEqual(await convert(await convert(png, "webp"), "png"), png);
  assert.ok((await optimize(lossy)).length <= lossy.length);
});
