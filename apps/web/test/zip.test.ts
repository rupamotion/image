import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { crc32, uniqueNames, zipBlobs } from "../src/lib/zip.ts";

const archive = async (files: { name: string; data: Uint8Array<ArrayBuffer> }[], date?: Date) => {
  const blobs = files.map(({ name, data }) => ({ name, blob: new Blob([data]) }));
  return new Uint8Array(await (await zipBlobs(blobs, date)).arrayBuffer());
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

test("empty archive is 22 bytes starting PK\\x05\\x06", async () => {
  const out = await archive([]);
  assert.equal(out.length, 22);
  assert.deepEqual(Array.from(out.subarray(0, 4)), [0x50, 0x4b, 0x05, 0x06]);
});

/** A blob that only says how large it is and counts how often it is read. */
class FakeBlob extends Blob {
  static reads = 0;
  #size: number;
  constructor(size: number) {
    super();
    this.#size = size;
  }
  override get size() {
    return this.#size;
  }
  override async arrayBuffer() {
    FakeBlob.reads++;
    return new ArrayBuffer(0);
  }
}

test("a batch over 4 GiB fails before any file is read", async () => {
  const files = [1, 2, 3].map((n) => ({ name: `${n}.bmp`, blob: new FakeBlob(2 ** 31) }));
  await assert.rejects(zipBlobs(files), /too large for one ZIP/);
  assert.equal(FakeBlob.reads, 0);
});

test("round trip through Python zipfile", async (t) => {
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
    writeFileSync(path, await archive(files, new Date(2026, 11, 20, 10, 30, 0)));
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

test("too many entries throws RangeError", async () => {
  const blob = new Blob();
  const files = Array.from({ length: 65536 }, (_, i) => ({ name: `f${i}`, blob }));
  await assert.rejects(zipBlobs(files), RangeError);
});

test("overlong name throws RangeError", async () => {
  await assert.rejects(zipBlobs([{ name: "a".repeat(65536), blob: new Blob() }]), RangeError);
});
