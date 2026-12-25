// The worker's side of the converter, with the real codec: the worker script
// runs here with a stand-in for its global scope.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import type { Job, Reply } from "../src/lib/converter.ts";

let receive: (event: { data: Job }) => void;
let answer: (reply: Reply) => void;
Object.assign(globalThis, {
  self: {
    addEventListener: (_: string, listener: typeof receive) => (receive = listener),
    postMessage: (reply: Reply) => answer(reply),
  },
});
await import("../src/lib/convert-worker.ts");

function ask(job: Job): Promise<Reply> {
  return new Promise((resolve) => {
    answer = resolve;
    receive({ data: job });
  });
}

const png = readFileSync(new URL("../../../tests/fixtures/png-rgb24.png", import.meta.url));

/** A file whose content cannot be read as a whole. */
class Unreadable extends Blob {
  #error: unknown;
  constructor(bytes: Uint8Array<ArrayBuffer>, error: unknown) {
    super([bytes]);
    this.#error = error;
  }
  override arrayBuffer(): Promise<ArrayBuffer> {
    return Promise.reject(this.#error);
  }
}

test("detection reads only the start of the file", async () => {
  const file = new Unreadable(new Uint8Array(png), new Error("read the whole file"));
  assert.deepEqual(await ask({ id: 1, type: "detect", file }), { id: 1, ok: true, value: "png" });
});

test("a brand late in an AVIF header is still found", async () => {
  const brands = "mif1".repeat(40) + "avif";
  const box = Buffer.from(`\0\0\0\0ftypmif1\0\0\0\0${brands}`, "latin1");
  box.writeUInt32BE(box.length);
  const file = new Blob([box, new Uint8Array(10_000)]);
  assert.deepEqual(await ask({ id: 2, type: "detect", file }), { id: 2, ok: true, value: "avif" });
});

test("conversion answers with the bytes", async () => {
  const file = new Blob([png]);
  const reply = await ask({ id: 3, type: "convert", file, to: "bmp", options: { from: "png" } });
  assert.ok(reply.ok && reply.value instanceof Uint8Array);
  assert.equal(Buffer.from(reply.value.subarray(0, 2)).toString(), "BM");
});

test("a damaged image is an ordinary error", async () => {
  const file = new Blob([png.subarray(0, 60)]);
  const reply = await ask({ id: 4, type: "convert", file, to: "bmp", options: {} });
  assert.ok(!reply.ok && !reply.fatal && reply.error);
});

test("a WebAssembly trap or a stack overflow is fatal", async () => {
  const trap = new WebAssembly.RuntimeError("unreachable");
  const wrapped = new Error("the image needs too much memory", { cause: trap });
  for (const error of [trap, wrapped, new RangeError("stack")]) {
    const file = new Unreadable(new Uint8Array(png), error);
    // oxlint-disable-next-line no-await-in-loop -- the worker takes one job at a time
    const reply = await ask({ id: 5, type: "convert", file, to: "bmp", options: {} });
    assert.ok(!reply.ok && reply.fatal);
    assert.match(reply.error, /the converter stopped/);
  }
});
