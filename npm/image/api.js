// Shared API. index.js (browsers, bundlers) and node.js differ only in how they
// load the WebAssembly modules.
//
// Each codec group is its own module (see WASM_MODULES in xtask), loaded the
// first time a format needs it: a page that only handles PNG never downloads
// the others. Converting between formats of two modules passes raw pixels
// from one to the other. The format list needs no module at all.
import { FORMATS, MODULES, VERSION } from "./wasm/formats.js";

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
 * First bytes that suggest a format, so that detection runs in the module
 * that reads it instead of loading another. Only a hint: Rust decides.
 * @type {[string, number[]][]}
 */
const SIGNATURES = [
  ["png", [0x89, 0x50, 0x4e, 0x47]],
  ["jpeg", [0xff, 0xd8, 0xff]],
  ["webp", [0x52, 0x49, 0x46, 0x46]],
];

/** Formats with a lossy mode: PNG (a palette), JPEG (always lossy) and WebP. */
const LOSSY_TARGETS = new Set(["png", "jpeg", "webp"]);

/** Module that detection loads when the first bytes suggest no other. */
const FALLBACK_MODULE = "basic";

/**
 * @typedef {{
 *   default: (options: { module_or_path: unknown }) => Promise<unknown>,
 *   detectFormat: (bytes: Uint8Array) => string | undefined,
 *   convert: (bytes: Uint8Array, to: string, from?: string, effort?: string, quality?: number) => Uint8Array,
 *   optimize: (bytes: Uint8Array, effort?: string, keepMetadata?: boolean, quality?: number) => Uint8Array,
 *   decodeRaw: (bytes: Uint8Array, from: string) => Uint8Array,
 *   encodeRaw: (raw: Uint8Array, to: string, effort?: string, quality?: number) => Uint8Array,
 * }} WasmModule
 */

/**
 * @param {Record<string, () => Promise<[WasmModule, unknown]>>} modules for each
 *   module name, its wasm-bindgen glue and what its init accepts
 */
export function createApi(modules) {
  /** @type {Map<string, Promise<WasmModule>>} */
  const loaded = new Map();

  /** @param {string} name */
  function load(name) {
    let ready = loaded.get(name);
    if (!ready) {
      const loader = modules[name];
      if (!loader) return Promise.reject(new Error(`no WebAssembly module "${name}"`));
      ready = loader().then(async ([glue, source]) => {
        await glue.default({ module_or_path: source });
        return glue;
      });
      // Allow a retry, for example after a network hiccup.
      ready.catch(() => loaded.delete(name));
      loaded.set(name, ready);
    }
    return ready;
  }

  /** @param {Uint8Array} bytes */
  async function detect(bytes) {
    const hint = SIGNATURES.find(([, start]) => start.every((b, i) => bytes[i] === b));
    const module = (hint && MODULES[hint[0]]) || FALLBACK_MODULE;
    return (await load(module)).detectFormat(bytes) ?? null;
  }

  return {
    async detectFormat(bytes) {
      return detect(toBytes(bytes));
    },
    async convert(bytes, to, options = {}) {
      const input = toBytes(bytes);
      const quality = lossyQuality(options);
      const target = parseFormat(to);
      if (quality !== undefined && !LOSSY_TARGETS.has(target.id)) {
        throw new Error("lossy mode applies to PNG, JPEG and WebP output");
      }
      const source = options.from ? parseFormat(options.from) : byId(await detect(input));
      if (!source) throw new Error("unknown image format");
      if (!source.decode) throw new Error(`reading ${source.name} is not supported yet`);
      if (!target.encode) throw new Error(`writing ${target.name} is not supported yet`);
      const effort = options.effort ?? undefined;
      const [reader, writer] = await Promise.all([
        load(MODULES[source.id]),
        load(MODULES[target.id]),
      ]);
      if (reader === writer) return reader.convert(input, target.id, source.id, effort, quality);
      return writer.encodeRaw(reader.decodeRaw(input, source.id), target.id, effort, quality);
    },
    async optimize(bytes, options = {}) {
      const input = toBytes(bytes);
      const quality = lossyQuality(options);
      const format = byId(await detect(input));
      if (!format?.optimize) {
        throw new Error(
          `optimizing ${format?.name ?? "this format"} is not supported yet; PNG, JPEG and WebP are`,
        );
      }
      const module = await load(MODULES[format.id]);
      return module.optimize(
        input,
        options.effort ?? undefined,
        options.keepMetadata ?? false,
        quality,
      );
    },
    async formats() {
      return structuredClone(FORMATS);
    },
    async version() {
      return VERSION;
    },
  };
}

/** @param {string | null} id */
function byId(id) {
  return FORMATS.find((f) => f.id === id);
}

/**
 * A format by id or file extension.
 * @param {string} name
 */
function parseFormat(name) {
  const lower = String(name).toLowerCase();
  const format = FORMATS.find((f) => f.id === lower || f.extensions.includes(lower));
  if (!format) throw new Error(`unknown format '${name}'`);
  return format;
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
