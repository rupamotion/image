/// <reference lib="webworker" />
/** Builds the ZIP of a batch away from the page, which stays responsive. */
import { type BlobFile, zipBlobs } from "./zip";

declare const self: DedicatedWorkerGlobalScope;

export type ZipReply = { ok: true; zip: Blob } | { ok: false; error: string };

self.addEventListener("message", (event: MessageEvent<BlobFile[]>) => {
  zipBlobs(event.data).then(
    (zip) => self.postMessage({ ok: true, zip } satisfies ZipReply, []),
    (error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      self.postMessage({ ok: false, error: message } satisfies ZipReply, []);
    },
  );
});
