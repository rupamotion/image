// Entry point for Node and Bun: reads the module from disk instead of fetching it.
import { readFile } from "node:fs/promises";
import { createApi } from "./api.js";

const api = createApi(() => readFile(new URL("./wasm/image_bg.wasm", import.meta.url)));

export const convert = api.convert;
export const detectFormat = api.detectFormat;
export const formats = api.formats;
export const optimize = api.optimize;
export const version = api.version;
