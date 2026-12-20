import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { crc32, uniqueNames, zip } from "../src/lib/zip.ts";

const concat = (parts: Uint8Array[]) => {
  const total = parts.reduce((n, p) => n + p.length, 0);
  const out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
};

const hex = (b: Uint8Array) => Buffer.from(b).toString("hex");

const PY = `
import sys, zipfile, json
z = zipfile.ZipFile(sys.argv[1])
infos = z.infolist()
print(json.dumps({
  "testzip": z.testzip(),
  "names": [i.filename for i in infos],
  "hex": [z.read(i).hex() for i in infos],
  "dates": [list(i.date_time) for i in infos],
  "flags": [i.flag_bits for i in infos],
}))
`;

const findPython = (): string | undefined => {
  for (const cmd of ["python3", "python"]) {
    const r = spawnSync(cmd, ["-I", "--version"], { encoding: "utf8" });
    if (!r.error && r.status === 0) return cmd;
  }
  return undefined;
};

test("crc32 known values", () => {
  assert.equal(crc32(new TextEncoder().encode("123456789")), 0xcbf43926);
  assert.equal(crc32(new Uint8Array()), 0);
});

test("uniqueNames resolves clashes without regard to case", () => {
  assert.deepEqual(uniqueNames(["photo.png", "photo.png", "Photo.png", "README", "README"]), [
    "photo.png",
    "photo-2.png",
    "Photo-3.png",
    "README",
    "README-2",
  ]);
});

test("uniqueNames skips names already used", () => {
  assert.deepEqual(uniqueNames(["a.png", "a-2.png", "a.png"]), ["a.png", "a-2.png", "a-3.png"]);
});

test("empty archive is 22 bytes starting PK\\x05\\x06", () => {
  const out = concat(zip([]));
  assert.equal(out.length, 22);
  assert.deepEqual(Array.from(out.subarray(0, 4)), [0x50, 0x4b, 0x05, 0x06]);
});

test("zip does not copy data", () => {
  const data = new Uint8Array([1, 2, 3]);
  assert.ok(zip([{ name: "a", data }]).includes(data));
});

test("round trip through Python zipfile", (t) => {
  const py = findPython();
  if (!py) {
    t.skip("neither python3 nor python runs");
    return;
  }
  const random = new Uint8Array(1000);
  for (let i = 0; i < random.length; i++) random[i] = (i * 131 + 7) % 256;
  const files = [
    { name: "a.png", data: random },
    { name: "ñandú.jpg", data: new Uint8Array([1, 2, 3]) },
    { name: "empty.bmp", data: new Uint8Array() },
  ];
  const dir = mkdtempSync(join(tmpdir(), "zip-test-"));
  try {
    const path = join(dir, "out.zip");
    writeFileSync(path, concat(zip(files, new Date(2026, 11, 20, 10, 30, 0))));
    const r = spawnSync(py, ["-I", "-c", PY, path], { encoding: "utf8" });
    assert.equal(r.status, 0, r.stderr);
    const got = JSON.parse(r.stdout);
    assert.equal(got.testzip, null);
    assert.deepEqual(got.names, ["a.png", "ñandú.jpg", "empty.bmp"]);
    assert.deepEqual(
      got.hex,
      files.map((f) => hex(f.data)),
    );
    for (const d of got.dates) assert.deepEqual(d, [2026, 12, 20, 10, 30, 0]);
    for (const f of got.flags) assert.ok(f & 0x800);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("too many entries throws RangeError", () => {
  const empty = new Uint8Array();
  const files = Array.from({ length: 65536 }, (_, i) => ({ name: `f${i}`, data: empty }));
  assert.throws(() => zip(files), RangeError);
});

test("overlong name throws RangeError", () => {
  assert.throws(() => zip([{ name: "a".repeat(65536), data: new Uint8Array() }]), RangeError);
});
