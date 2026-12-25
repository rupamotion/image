// The page's side of the converter, against a fake worker: what is queued,
// what cancelling and crashing do to the other jobs, and which replies count.
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import type { Job, Reply } from "../src/lib/converter.ts";

class FakeWorker extends EventTarget {
  static all: FakeWorker[] = [];
  jobs: Job[] = [];
  terminated = false;

  constructor() {
    super();
    FakeWorker.all.push(this);
  }

  postMessage(job: Job) {
    this.jobs.push(job);
  }

  terminate() {
    this.terminated = true;
  }

  reply(data: Reply) {
    this.dispatchEvent(new MessageEvent("message", { data }));
  }

  /** Answers the latest job. */
  finish(value = new Uint8Array([1])) {
    this.reply({ id: this.jobs.at(-1)!.id, ok: true, value });
  }

  crash(message = "") {
    const event = Object.assign(new Event("error", { cancelable: true }), { message });
    this.dispatchEvent(event);
  }
}

Object.assign(globalThis, { Worker: FakeWorker });

type Converter = typeof import("../src/lib/converter.ts");
let loads = 0;
let convertInWorker: Converter["convertInWorker"];
let detectInWorker: Converter["detectInWorker"];

/** The names of the files each worker was given. */
const given = () => FakeWorker.all.map((w) => w.jobs.map((job) => (job.file as File).name));
const settled = () => new Promise((resolve) => setImmediate(resolve));
const convert = (name: string, signal?: AbortSignal) =>
  convertInWorker(new File([], name), "png", {}, signal);

beforeEach(async () => {
  FakeWorker.all = [];
  // A new query gives a new module, with an empty queue and no worker.
  const url = new URL(`../src/lib/converter.ts?${loads++}`, import.meta.url);
  ({ convertInWorker, detectInWorker } = (await import(url.href)) as Converter);
});

test("the worker gets one job at a time, in order", async () => {
  const first = convert("a");
  const second = convert("b");
  await settled();
  assert.deepEqual(given(), [["a"]]);
  FakeWorker.all[0]!.finish(new Uint8Array([1]));
  assert.deepEqual(await first, new Uint8Array([1]));
  await settled();
  assert.deepEqual(given(), [["a", "b"]]);
  FakeWorker.all[0]!.finish(new Uint8Array([2]));
  assert.deepEqual(await second, new Uint8Array([2]));
});

test("detection resolves to the format or null", async () => {
  const format = detectInWorker(new File([], "a"));
  await settled();
  const [worker] = FakeWorker.all;
  worker!.reply({ id: worker!.jobs[0]!.id, ok: true, value: null });
  assert.equal(await format, null);
});

test("cancelling the running job replaces the worker and keeps the queue", async () => {
  const controller = new AbortController();
  const first = convert("a", controller.signal);
  const second = convert("b");
  await settled();
  controller.abort();
  await assert.rejects(first, { name: "AbortError" });
  await settled();
  assert.equal(FakeWorker.all[0]!.terminated, true);
  assert.deepEqual(given(), [["a"], ["b"]]);
  FakeWorker.all[1]!.finish();
  await second;
});

test("cancelling a waiting job leaves the running one alone", async () => {
  const controller = new AbortController();
  const first = convert("a");
  const second = convert("b", controller.signal);
  const third = convert("c");
  await settled();
  controller.abort();
  await assert.rejects(second, { name: "AbortError" });
  assert.equal(FakeWorker.all[0]!.terminated, false);
  FakeWorker.all[0]!.finish();
  await first;
  await settled();
  assert.deepEqual(given(), [["a", "c"]]);
  FakeWorker.all[0]!.finish();
  await third;
});

test("clearing a whole batch starts no worker on the way", async () => {
  const controllers = ["a", "b", "c"].map((name) => {
    const controller = new AbortController();
    convert(name, controller.signal).catch(() => {});
    return controller;
  });
  await settled();
  for (const controller of controllers) controller.abort();
  await settled();
  assert.deepEqual(given(), [["a"]]);
});

test("an aborted signal queues nothing, and a late abort does nothing", async () => {
  await assert.rejects(convert("a", AbortSignal.abort()), { name: "AbortError" });
  await settled();
  assert.deepEqual(given(), []);

  const controller = new AbortController();
  const done = convert("b", controller.signal);
  await settled();
  FakeWorker.all[0]!.finish();
  await done;
  controller.abort();
  assert.equal(FakeWorker.all[0]!.terminated, false);
});

test("a stale reply answers no other job", async () => {
  const controller = new AbortController();
  const first = convert("a", controller.signal);
  const second = convert("b");
  await settled();
  const [old] = FakeWorker.all;
  controller.abort();
  await assert.rejects(first);
  await settled();
  // From the replaced worker, once for its own job and once with the new job's number.
  old!.finish(new Uint8Array([9]));
  old!.reply({
    id: FakeWorker.all[1]!.jobs[0]!.id,
    ok: true,
    value: new Uint8Array([9]),
  });
  // From the current worker, for a job that is not running.
  FakeWorker.all[1]!.reply({ id: 999, ok: true, value: new Uint8Array([9]) });
  FakeWorker.all[1]!.finish(new Uint8Array([2]));
  assert.deepEqual(await second, new Uint8Array([2]));
});

test("an ordinary error keeps the worker", async () => {
  const first = convert("a");
  const second = convert("b");
  await settled();
  const [worker] = FakeWorker.all;
  worker!.reply({ id: worker!.jobs[0]!.id, ok: false, error: "damaged", fatal: false });
  await assert.rejects(first, { message: "damaged" });
  await settled();
  assert.deepEqual(given(), [["a", "b"]]);
  worker!.finish();
  await second;
});

test("a fatal error replaces the worker and keeps the queue", async () => {
  const first = convert("a");
  const second = convert("b");
  await settled();
  const [worker] = FakeWorker.all;
  worker!.reply({ id: worker!.jobs[0]!.id, ok: false, error: "stopped", fatal: true });
  await assert.rejects(first, { message: "stopped" });
  await settled();
  assert.equal(worker!.terminated, true);
  assert.deepEqual(given(), [["a"], ["b"]]);
  FakeWorker.all[1]!.finish();
  await second;
});

test("a crash fails only the running job", async () => {
  const first = convert("a");
  const second = convert("b");
  await settled();
  FakeWorker.all[0]!.crash();
  await assert.rejects(first, { message: "the converter stopped" });
  await settled();
  assert.deepEqual(given(), [["a"], ["b"]]);
  FakeWorker.all[1]!.finish();
  await second;
});
