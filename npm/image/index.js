// Entry point for browsers, bundlers, Deno and edge runtimes. Each module is
// listed literally, so bundlers find and copy the files.
import { createApi } from "./api.js";

const api = createApi({
  basic: async () => [
    await import("./wasm/basic.js"),
    new URL("./wasm/basic_bg.wasm", import.meta.url),
  ],
  png: async () => [await import("./wasm/png.js"), new URL("./wasm/png_bg.wasm", import.meta.url)],
  jpeg: async () => [
    await import("./wasm/jpeg.js"),
    new URL("./wasm/jpeg_bg.wasm", import.meta.url),
  ],
  webp: async () => [
    await import("./wasm/webp.js"),
    new URL("./wasm/webp_bg.wasm", import.meta.url),
  ],
});

export const convert = api.convert;
export const detectFormat = api.detectFormat;
export const dispose = api.dispose;
export const formats = api.formats;
export const optimize = api.optimize;
export const version = api.version;
