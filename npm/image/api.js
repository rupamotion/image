// Shared API. index.js (browsers, bundlers) and node.js differ only in how they
// load the WebAssembly module.
import initWasm, {
  convert as wasmConvert,
  detectFormat as wasmDetectFormat,
  formatsJson as wasmFormatsJson,
  optimize as wasmOptimize,
  version as wasmVersion,
} from "./wasm/image.js";

/** Quality used by lossy mode when none is given. */
const DEFAULT_QUALITY = 80;

/**
 * The quality to pass to WebAssembly: a number in lossy mode, `undefined` in
 * lossless mode. `quality` alone implies lossy mode.
 *
 * @param {{ mode?: string, quality?: number }} options
 * @returns {number | undefined}
 */
function lossyQuality(options) {
  const mode = options.mode ?? (options.quality === undefined ? "lossless" : "lossy");
  if (mode === "lossless") {
    if (options.quality !== undefined) {
      throw new TypeError('quality only applies with mode "lossy"');
    }
    return undefined;
  }
  if (mode !== "lossy") {
    throw new TypeError(`unknown mode "${mode}"; use "lossless" or "lossy"`);
  }
  const quality = options.quality ?? DEFAULT_QUALITY;
  if (!Number.isInteger(quality) || quality < 0 || quality > 100) {
    throw new RangeError("quality must be a whole number from 0 to 100");
  }
  return quality;
}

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
        lossyQuality(options),
      );
    },
    async optimize(bytes, options = {}) {
      await load();
      return wasmOptimize(
        toBytes(bytes),
        options.effort ?? undefined,
        options.keepMetadata ?? false,
        lossyQuality(options),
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
