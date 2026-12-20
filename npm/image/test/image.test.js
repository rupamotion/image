import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

// Self-reference through package.json "exports", like a real consumer.
import { convert, detectFormat, formats, optimize, version } from "@rupamotion/image";

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

test("detects formats from bytes", async () => {
  assert.equal(await detectFormat(PNG), "png");
  assert.equal(await detectFormat(PNG.buffer), "png");
  assert.equal(await detectFormat(new Uint8Array([1, 2, 3])), null);
});

test("rejects non-byte input", async () => {
  await assert.rejects(detectFormat("not bytes"), TypeError);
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
  await assert.rejects(optimize(png, { effort: "extreme" }), /unknown effort/);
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

const exe = process.platform === "win32" ? "rupa-image.exe" : "rupa-image";
const binary = fileURLToPath(new URL(`../../../target/debug/${exe}`, import.meta.url));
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
