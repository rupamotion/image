/// <reference lib="webworker" />
/**
 * The converter's own thread: WebAssembly encodes run here, so the page stays
 * responsive and its animations keep playing. Jobs run one at a time, in the
 * order they came; a job cancelled before it starts is skipped.
 */
import { convert, detectFormat } from "@rupamotion/image";
import type { Job, Reply } from "./converter";

declare const self: DedicatedWorkerGlobalScope;

const queue: Job[] = [];
const cancelled = new Set<number>();
let running = false;

self.addEventListener("message", (event: MessageEvent<Job | { type: "cancel"; id: number }>) => {
  const message = event.data;
  if (message.type === "cancel") {
    cancelled.add(message.id);
    return;
  }
  queue.push(message);
  if (!running) next();
});

/** Runs the next job that was not cancelled, then the one after it. */
function next() {
  const job = queue.shift();
  if (job === undefined) {
    cancelled.clear();
    running = false;
    return;
  }
  running = true;
  if (cancelled.delete(job.id)) {
    next();
    return;
  }
  // The timeout lets cancel messages that came during the encode arrive first.
  void work(job).then(() => setTimeout(next, 0));
}

async function work(job: Job) {
  try {
    if (job.type === "detect") {
      const format = await detectFormat(job.bytes);
      reply({ id: job.id, ok: true, value: format });
    } else {
      const bytes = await convert(job.bytes, job.to, job.options);
      reply({ id: job.id, ok: true, value: bytes }, [bytes.buffer]);
    }
  } catch (error) {
    reply({ id: job.id, ok: false, error: error instanceof Error ? error.message : String(error) });
  }
}

function reply(message: Reply, transfer: Transferable[] = []) {
  self.postMessage(message, transfer);
}
