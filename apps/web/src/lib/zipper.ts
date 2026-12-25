import type { BlobFile } from "./zip";
import type { ZipReply } from "./zip-worker";

/** `zipBlobs` in a worker of its own, so a running conversion does not hold it up. */
export function zipInWorker(files: BlobFile[]): Promise<Blob> {
  return new Promise<Blob>((resolve, reject) => {
    const worker = new Worker(new URL("./zip-worker.ts", import.meta.url), {
      type: "module",
      name: "zip",
    });
    worker.addEventListener("message", (event: MessageEvent<ZipReply>) => {
      worker.terminate();
      if (event.data.ok) resolve(event.data.zip);
      else reject(new Error(event.data.error));
    });
    worker.addEventListener("error", (event) => {
      event.preventDefault();
      worker.terminate();
      reject(new Error(event.message || "the ZIP writer stopped"));
    });
    worker.postMessage(files, []);
  });
}
