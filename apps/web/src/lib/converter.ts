/**
 * The page's side of the converter worker (`convert-worker.ts`): the same
 * `detectFormat` and `convert` as `@rupamotion/image`, for a file, off the main
 * thread. The queue lives here and the worker gets one job at a time, because
 * an encode cannot be interrupted from inside: cancelling the running job, or a
 * crash, replaces the worker while the jobs still waiting stay in the queue.
 */
import type { ConvertOptions, Format } from "@rupamotion/image";

/** Image bytes that crossed from the worker: always backed by a plain ArrayBuffer. */
export type Bytes = Uint8Array<ArrayBuffer>;

/** Files cross as references: the worker reads one when its job starts. */
type Work =
  | { type: "detect"; file: Blob }
  | { type: "convert"; file: Blob; to: Format; options: ConvertOptions };

export type Job = Work & { id: number };

export type Reply =
  | { id: number; ok: true; value: Bytes | Format | null }
  /** `fatal`: the WebAssembly instance may be broken, so the worker must go. */
  | { id: number; ok: false; error: string; fatal: boolean };

type Task = {
  job: Job;
  resolve: (value: Bytes | Format | null) => void;
  reject: (reason: unknown) => void;
};

let worker: Worker | undefined;
let running: Task | undefined;
let waiting: Task[] = [];
let nextId = 1;

function start(): Worker {
  const started = new Worker(new URL("./convert-worker.ts", import.meta.url), {
    type: "module",
    name: "converter",
  });
  started.addEventListener("message", (event: MessageEvent<Reply>) => {
    const reply = event.data;
    // A reply can still be on its way when its worker is replaced.
    if (worker !== started || running?.job.id !== reply.id) return;
    const task = running;
    running = undefined;
    if (reply.ok) task.resolve(reply.value);
    else {
      if (reply.fatal) stop();
      task.reject(new Error(reply.error));
    }
    queueMicrotask(next);
  });
  // The worker could not start, or crashed outside a job's own error handling.
  started.addEventListener("error", (event) => {
    event.preventDefault();
    if (worker !== started) return;
    const task = running;
    stop();
    task?.reject(new Error(event.message || "the converter stopped"));
    queueMicrotask(next);
  });
  return started;
}

/** Ends the worker and whatever it is doing. The next job starts a new one. */
function stop() {
  worker?.terminate();
  worker = undefined;
  running = undefined;
}

function next() {
  if (running) return;
  running = waiting.shift();
  if (!running) return;
  worker ??= start();
  worker.postMessage(running.job, []);
}

function send(work: Work, signal?: AbortSignal): Promise<Bytes | Format | null> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) {
      reject(signal.reason);
      return;
    }
    const job = { ...work, id: nextId++ };
    const abort = () => {
      if (running === task) stop();
      else waiting = waiting.filter((other) => other !== task);
      reject(signal?.reason);
      queueMicrotask(next);
    };
    const task: Task = {
      job,
      resolve: (value) => {
        signal?.removeEventListener("abort", abort);
        resolve(value);
      },
      reject: (reason) => {
        signal?.removeEventListener("abort", abort);
        reject(reason);
      },
    };
    signal?.addEventListener("abort", abort, { once: true });
    waiting.push(task);
    // Later, not now: clearing a batch cancels every job in one go, and must
    // not start a worker for each job on the way.
    queueMicrotask(next);
  });
}

/** The format of an image file, as `detectFormat` does. Reads only its start. */
export async function detectInWorker(file: Blob, signal?: AbortSignal): Promise<Format | null> {
  return (await send({ type: "detect", file }, signal)) as Format | null;
}

/** The image file in another format, as `convert` does. */
export async function convertInWorker(
  file: Blob,
  to: Format,
  options: ConvertOptions,
  signal?: AbortSignal,
): Promise<Bytes> {
  return (await send({ type: "convert", file, to, options }, signal)) as Bytes;
}
