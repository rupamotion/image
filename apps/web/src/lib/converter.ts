/**
 * The page's side of the converter worker (`convert-worker.ts`): the same
 * `detectFormat` and `convert` as `@rupamotion/image`, run off the main
 * thread. The worker starts with the first job. An aborted job is skipped if
 * it has not started, and its result is dropped if it has.
 */
import type { ConvertOptions, Format } from "@rupamotion/image";

/** Image bytes that crossed from the worker: always backed by a plain ArrayBuffer. */
export type Bytes = Uint8Array<ArrayBuffer>;

type Work =
  | { type: "detect"; bytes: Uint8Array }
  | { type: "convert"; bytes: Uint8Array; to: Format; options: ConvertOptions };

export type Job = Work & { id: number };

export type Reply =
  | { id: number; ok: true; value: Bytes | Format | null }
  | { id: number; ok: false; error: string };

type Waiting = { resolve: (value: Bytes | Format | null) => void; reject: (e: Error) => void };

let worker: Worker | undefined;
const waiting = new Map<number, Waiting>();
let nextId = 1;

function start(): Worker {
  if (worker) return worker;
  const started = new Worker(new URL("./convert-worker.ts", import.meta.url), {
    type: "module",
    name: "converter",
  });
  started.addEventListener("message", (event: MessageEvent<Reply>) => {
    const reply = event.data;
    const job = waiting.get(reply.id);
    if (!job) return;
    waiting.delete(reply.id);
    if (reply.ok) job.resolve(reply.value);
    else job.reject(new Error(reply.error));
  });
  started.addEventListener("error", (event) => {
    // The worker could not start or crashed: fail every job, start afresh next time.
    event.preventDefault();
    const error = new Error(event.message || "the converter stopped");
    for (const job of waiting.values()) job.reject(error);
    waiting.clear();
    started.terminate();
    worker = undefined;
  });
  worker = started;
  return started;
}

function send(
  job: Work,
  transfer: Transferable[],
  signal?: AbortSignal,
): Promise<Bytes | Format | null> {
  if (signal?.aborted) return Promise.reject(signal.reason);
  const id = nextId++;
  const target = start();
  return new Promise((resolve, reject) => {
    waiting.set(id, { resolve, reject });
    signal?.addEventListener(
      "abort",
      () => {
        if (!waiting.delete(id)) return;
        target.postMessage({ type: "cancel", id }, []);
        reject(signal.reason);
      },
      { once: true },
    );
    target.postMessage({ ...job, id }, transfer);
  });
}

/** The format of an image, as `detectFormat` does. The bytes are copied. */
export async function detectInWorker(
  bytes: Uint8Array,
  signal?: AbortSignal,
): Promise<Format | null> {
  return (await send({ type: "detect", bytes }, [], signal)) as Format | null;
}

/**
 * The image in another format, as `convert` does. The bytes move to the
 * worker: afterwards `bytes` is empty on this side.
 */
export async function convertInWorker(
  bytes: Uint8Array,
  to: Format,
  options: ConvertOptions,
  signal?: AbortSignal,
): Promise<Bytes> {
  return (await send({ type: "convert", bytes, to, options }, [bytes.buffer], signal)) as Bytes;
}
