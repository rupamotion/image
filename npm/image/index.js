// Entry point for browsers, bundlers, Deno and edge runtimes.
import { createApi } from "./api.js";

const api = createApi(async () => new URL("./wasm/image_bg.wasm", import.meta.url));

export const convert = api.convert;
export const detectFormat = api.detectFormat;
export const formats = api.formats;
export const optimize = api.optimize;
export const version = api.version;
