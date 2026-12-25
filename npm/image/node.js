// Entry point for Node and Bun: reads the modules from disk instead of fetching them.
import { readFile } from "node:fs/promises";
import { createApi } from "./api.js";

const api = createApi({
  basic: async () => [
    await import("./wasm/basic.js"),
    await readFile(new URL("./wasm/basic_bg.wasm", import.meta.url)),
  ],
  png: async () => [
    await import("./wasm/png.js"),
    await readFile(new URL("./wasm/png_bg.wasm", import.meta.url)),
  ],
  jpeg: async () => [
    await import("./wasm/jpeg.js"),
    await readFile(new URL("./wasm/jpeg_bg.wasm", import.meta.url)),
  ],
  webp: async () => [
    await import("./wasm/webp.js"),
    await readFile(new URL("./wasm/webp_bg.wasm", import.meta.url)),
  ],
});

export const convert = api.convert;
export const detectFormat = api.detectFormat;
export const dispose = api.dispose;
export const formats = api.formats;
export const optimize = api.optimize;
export const version = api.version;
