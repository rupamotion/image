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

const EFFORTS = new Set(["fast", "default", "max"]);

/** `maxPixels` travels as a u32; no format here can hold more pixels anyway. */
const LARGEST_MAX_PIXELS = 0xffff_ffff;

/**
 * Checks the options that `convert` and `optimize` share. `null` counts as not
 * given, for options and for each of their fields.
 *
 * @param {{ effort?: string | null, mode?: string | null, quality?: number | null,
 *   maxPixels?: number | null } | null | undefined} options
 */
function checkOptions(options) {
  if (options !== undefined && typeof options !== "object") {
    throw new TypeError("options must be an object");
  }
  const { effort, maxPixels } = options ?? {};
  if (effort != null && !EFFORTS.has(effort)) {
    throw new TypeError(`unknown effort "${effort}"; use "fast", "default" or "max"`);
  }
  if (maxPixels != null && !(Number.isSafeInteger(maxPixels) && maxPixels > 0)) {
    throw new RangeError("maxPixels must be a whole number above 0");
  }
  return {
    effort: effort ?? undefined,
    quality: lossyQuality(options ?? {}),
    maxPixels: maxPixels == null ? undefined : Math.min(maxPixels, LARGEST_MAX_PIXELS),
  };
}

/**
 * The quality to pass to WebAssembly: a number in lossy mode, `undefined` in
 * lossless mode. `quality` alone implies lossy mode.
 *
 * @param {{ mode?: string | null, quality?: number | null }} options
 * @returns {number | undefined}
 */
function lossyQuality(options) {
  const given = options.quality ?? undefined;
  const mode = options.mode ?? (given === undefined ? "lossless" : "lossy");
  if (mode === "lossless") {
    if (given !== undefined) {
      throw new TypeError('quality only applies with mode "lossy"');
    }
    return undefined;
  }
  if (mode !== "lossy") {
    throw new TypeError(`unknown mode "${mode}"; use "lossless" or "lossy"`);
  }
  const quality = given ?? DEFAULT_QUALITY;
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
 *   (options: { module_or_path: unknown }): Promise<unknown>,
 *   detectFormat: (bytes: Uint8Array) => string | undefined,
 *   convert: (bytes: Uint8Array, to: string, from?: string, effort?: string, quality?: number, maxPixels?: number) => Uint8Array,
 *   optimize: (bytes: Uint8Array, effort?: string, keepMetadata?: boolean, quality?: number, maxPixels?: number) => Uint8Array,
 *   decodeRaw: (bytes: Uint8Array, from: string, maxPixels?: number) => Uint8Array,
 *   encodeRaw: (raw: Uint8Array, to: string, effort?: string, quality?: number) => Uint8Array,
 * }} WasmModule a WebAssembly module: a function that starts it, with its exports
 *
 * @typedef {{ module: WasmModule, trapped: boolean }} Instance a started module
 * @typedef {Map<string, Promise<Instance>>} Cache instances by module name
 */

/**
 * @param {Record<string, () => Promise<[{ create: () => WasmModule }, unknown]>>} modules
 *   for each module name, its generated file in wasm/ and what starting it accepts
 */
export function createApi(modules) {
  /**
   * Every call keeps the cache it started with. So `dispose` can put a new one
   * here at any time: the old instances are freed after the last call that
   * uses them.
   * @type {Cache}
   */
  let current = new Map();

  /** @param {Cache} cache @param {string} name */
  function load(cache, name) {
    const existing = cache.get(name);
    if (existing) return existing;
    const loader = modules[name];
    if (!loader) return Promise.reject(new Error(`no WebAssembly module "${name}"`));
    const ready = loader().then(async ([file, source]) => {
      const module = file.create();
      await module({ module_or_path: source });
      return { module, trapped: false };
    });
    cache.set(name, ready);
    // Allow a retry, for example after a network hiccup.
    ready.catch(() => cache.delete(name));
    return ready;
  }

  /**
   * Runs `work` on an instance of a module. Rust reports failures as plain `Error`s.
   * Anything else, such as running out of memory, stopped the instance halfway:
   * it is not used again.
   *
   * @template T
   * @param {Cache} cache
   * @param {string} name
   * @param {(module: WasmModule) => T} work
   * @returns {Promise<T>}
   */
  async function run(cache, name, work) {
    const instance = await load(cache, name);
    // Another call may have broken it while this one waited.
    if (instance.trapped) return run(cache, name, work);
    try {
      return work(instance.module);
    } catch (error) {
      if (error?.constructor === Error) throw error;
      instance.trapped = true;
      cache.delete(name);
      throw new Error(`the image needs too much memory, or this is a bug (${error?.message})`, {
        cause: error,
      });
    }
  }

  /** @param {Cache} cache @param {Uint8Array} bytes */
  async function detect(cache, bytes) {
    const hint = SIGNATURES.find(([, start]) => start.every((b, i) => bytes[i] === b));
    const name = (hint && MODULES[hint[0]]) || FALLBACK_MODULE;
    return (await run(cache, name, (module) => module.detectFormat(bytes))) ?? null;
  }

  return {
    async detectFormat(bytes) {
      return detect(current, toBytes(bytes));
    },
    async convert(bytes, to, options) {
      const cache = current;
      const input = toBytes(bytes);
      const { effort, quality, maxPixels } = checkOptions(options);
      const target = parseFormat(to);
      if (quality !== undefined && !LOSSY_TARGETS.has(target.id)) {
        throw new Error("lossy mode applies to PNG, JPEG and WebP output");
      }
      const from = options?.from;
      const source = from == null ? byId(await detect(cache, input)) : parseFormat(from);
      if (!source) throw new Error("unknown image format");
      if (!source.decode) throw new Error(`reading ${source.name} is not supported yet`);
      if (!target.encode) throw new Error(`writing ${target.name} is not supported yet`);
      const [reader, writer] = [MODULES[source.id], MODULES[target.id]];
      if (reader === writer) {
        return run(cache, reader, (module) =>
          module.convert(input, target.id, source.id, effort, quality, maxPixels),
        );
      }
      // Load both at once; `run` reports a failure.
      load(cache, writer).catch(() => {});
      const raw = await run(cache, reader, (module) =>
        module.decodeRaw(input, source.id, maxPixels),
      );
      return run(cache, writer, (module) => module.encodeRaw(raw, target.id, effort, quality));
    },
    async optimize(bytes, options) {
      const cache = current;
      const input = toBytes(bytes);
      const { effort, quality, maxPixels } = checkOptions(options);
      const format = byId(await detect(cache, input));
      if (!format?.optimize) {
        throw new Error(
          `optimizing ${format?.name ?? "this format"} is not supported yet; PNG, JPEG and WebP are`,
        );
      }
      const keepMetadata = options?.keepMetadata ?? false;
      return run(cache, MODULES[format.id], (module) =>
        module.optimize(input, effort, keepMetadata, quality, maxPixels),
      );
    },
    async formats() {
      return structuredClone(FORMATS);
    },
    async version() {
      return VERSION;
    },
    dispose() {
      current = new Map();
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

/**
 * A view of the caller's bytes. Not `instanceof`: a buffer from an iframe, a
 * `vm` context or a test runner has another realm's constructor.
 *
 * @param {ArrayBufferLike | ArrayBufferView} input
 */
function toBytes(input) {
  if (ArrayBuffer.isView(input)) {
    return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  }
  const tag = Object.prototype.toString.call(input);
  if (tag === "[object ArrayBuffer]" || tag === "[object SharedArrayBuffer]") {
    return new Uint8Array(input);
  }
  throw new TypeError("expected a Uint8Array, ArrayBuffer or typed array");
}
