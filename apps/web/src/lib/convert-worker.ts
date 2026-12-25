/// <reference lib="webworker" />
/**
 * The converter's own thread: WebAssembly encodes run here, so the page stays
 * responsive and its animations keep playing. It does one job per message; the
 * queue and cancelling are the page's part (`converter.ts`).
 */
import { convert, detectFormat } from "@rupamotion/image";
import type { Job, Reply } from "./converter";

declare const self: DedicatedWorkerGlobalScope;

/**
 * How much of a file detection reads. Signatures end within 32 bytes; AVIF and
 * HEIF list their brands in a first box that is far smaller than this.
 */
const HEAD = 4096;

self.addEventListener("message", (event: MessageEvent<Job>) => void work(event.data));

async function work(job: Job) {
  try {
    if (job.type === "detect") {
      const format = await detectFormat(await read(job.file.slice(0, HEAD)));
      reply({ id: job.id, ok: true, value: format });
    } else {
      const bytes = await convert(await read(job.file), job.to, job.options);
      reply({ id: job.id, ok: true, value: bytes }, [bytes.buffer]);
    }
  } catch (error) {
    const fatal = breaksInstance(error);
    const message = error instanceof Error ? error.message : String(error);
    reply({
      id: job.id,
      ok: false,
      // A trap says no more than "unreachable".
      error: fatal ? "the converter stopped; the image may be too large" : message,
      fatal,
    });
  }
}

async function read(file: Blob): Promise<Uint8Array> {
  return new Uint8Array(await file.arrayBuffer());
}

/**
 * Whether the error may leave the WebAssembly instance in a broken state: a
 * trap, or a stack overflow (a RangeError, or Firefox's InternalError). The
 * package replaces such an instance itself and reports the error as a `cause`;
 * a new worker also gives its memory back at once.
 */
function breaksInstance(error: unknown): boolean {
  return (
    (error instanceof Error && error.cause !== undefined && breaksInstance(error.cause)) ||
    error instanceof WebAssembly.RuntimeError ||
    error instanceof RangeError ||
    (error instanceof Error && error.name === "InternalError")
  );
}

function reply(message: Reply, transfer: Transferable[] = []) {
  self.postMessage(message, transfer);
}
