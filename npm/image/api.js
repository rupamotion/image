// Shared API. index.js (browsers, bundlers) and node.js differ only in how they
// load the WebAssembly module.
import initWasm, {
  convert as wasmConvert,
  detectFormat as wasmDetectFormat,
  formatsJson as wasmFormatsJson,
  optimize as wasmOptimize,
  version as wasmVersion,
} from "./wasm/image.js";

/**
 * @param {() => Promise<unknown>} loadModule resolves to what wasm-bindgen's init accepts
 */
export function createApi(loadModule) {
  /** @type {Promise<void> | undefined} */
  let ready;
  /** @type {unknown[] | undefined} */
  let formatList;

  function load() {
    ready ??= loadModule()
      .then((module) => initWasm({ module_or_path: module }))
      .then(() => undefined)
      .catch((error) => {
        // Allow a retry, for example after a network hiccup.
        ready = undefined;
        throw error;
      });
    return ready;
  }

  return {
    async detectFormat(bytes) {
      await load();
      return wasmDetectFormat(toBytes(bytes)) ?? null;
    },
    async convert(bytes, to, options = {}) {
      await load();
      return wasmConvert(
        toBytes(bytes),
        to,
        options.from ?? undefined,
        options.effort ?? undefined,
      );
    },
    async optimize(bytes, options = {}) {
      await load();
      return wasmOptimize(
        toBytes(bytes),
        options.effort ?? undefined,
        options.keepMetadata ?? false,
      );
    },
    async formats() {
      await load();
      formatList ??= JSON.parse(wasmFormatsJson());
      return structuredClone(formatList);
    },
    async version() {
      await load();
      return wasmVersion();
    },
  };
}

/** @param {Uint8Array | ArrayBuffer | ArrayBufferView} input */
function toBytes(input) {
  if (input instanceof Uint8Array) return input;
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  if (ArrayBuffer.isView(input)) {
    return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  }
  throw new TypeError("expected a Uint8Array, ArrayBuffer or typed array");
}
