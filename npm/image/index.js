// Entry point for browsers, bundlers, Deno and edge runtimes.
import { createApi } from "./api.js";

const api = createApi(async () => new URL("./wasm/image_bg.wasm", import.meta.url));

export const detectFormat = api.detectFormat;
export const version = api.version;
