# @rupamotion/image

**Tiny. Fast. Private.** Compress and convert images in the browser, in Node and in your terminal. Your images never leave your device.

- Makes PNG, JPEG and WebP smaller, with every pixel kept or with adjustable quality
- Converts between PNG, JPEG, WebP, BMP, QOI, Netpbm and TGA
- Includes TypeScript types, and loads only the formats you use

## Install

```sh
npm install @rupamotion/image
```

Works in browsers, bundlers (Vite, webpack, Rollup), Node 20 or newer, Deno and Bun. The API may change before 1.0.

## JavaScript

```js
import { readFile, writeFile } from "node:fs/promises";
import { convert, optimize } from "@rupamotion/image";

const input = await readFile("photo.png");

await writeFile("photo.min.png", await optimize(input)); // same pixels, fewer bytes
await writeFile("photo.webp", await convert(input, "webp", { quality: 80 })); // lossy WebP
```

Functions take a `Uint8Array`, an `ArrayBuffer` or another typed array, and return a promise. It rejects with an `Error` when an image is damaged or a format is not supported.

| Function                           | Resolves to                                                      |
| ---------------------------------- | ---------------------------------------------------------------- |
| `optimize(bytes, options?)`        | A smaller file in the same format, or the input if none is found |
| `convert(bytes, format, options?)` | The image in another format                                      |
| `detectFormat(bytes)`              | The format, such as `"png"`, or `null`                           |
| `formats()`                        | Every known format and what this version can do with it          |
| `version()`                        | The version of the library                                       |

`dispose()` frees the memory the library holds. Calls in progress finish normally, and the next call loads what it needs again.

### Options

| Option         | Default      | Meaning                                                                     |
| -------------- | ------------ | --------------------------------------------------------------------------- |
| `quality`      | none         | 0 to 100. Setting it turns on lossy mode, for PNG, JPEG and WebP            |
| `mode`         | `"lossless"` | `"lossless"` or `"lossy"`. Lossy without `quality` uses 80                  |
| `effort`       | `"default"`  | `"fast"`, `"default"` or `"max"`: how hard to search for a small file       |
| `maxPixels`    | 70 million   | Refuse images with more pixels than this                                    |
| `keepMetadata` | `false`      | `optimize` only. Keep text, time, Exif and data after a JPEG image          |
| `from`         | detected     | `convert` only. The source format; TGA cannot be detected, so it needs this |

Converting another format to JPEG is always lossy, at quality 80 unless you set one. Lossy PNG uses at most 256 colors, and stays lossless when that cannot reach the quality.

The color profile and the orientation always stay when optimizing. Converting keeps the color profile between PNG, JPEG and WebP; other formats cannot store one.

### In the browser

With Vite, exclude the package from pre-bundling, which would separate it from its `.wasm` files:

```js
// vite.config.js
export default {
  optimizeDeps: { exclude: ["@rupamotion/image"] },
};
```

Compressing a large image blocks the thread it runs on, so use a Web Worker in pages. The [JavaScript guide](https://github.com/rupamotion/image/blob/main/apps/web/src/content/docs/javascript.md) has complete examples.

## Command line

```sh
npx @rupamotion/image optimize photo.png -d small            # same pixels, saved in small/
npx @rupamotion/image optimize photo.jpg -q 75 -d small      # choose the quality
npx @rupamotion/image convert photo.jpg --to webp -q 80      # lossy WebP
```

Install it globally to use the shorter name `rupa-image`:

```sh
npm install --global @rupamotion/image
rupa-image --help
```

npm installs one native binary for your system: Windows, macOS or Linux, on x64 or arm64. The [command line guide](https://github.com/rupamotion/image/blob/main/apps/web/src/content/docs/cli.md) lists every option. The exit code is 0 when every file succeeded, 1 when one failed, 2 for wrong options, and 127 when the native binary is missing or cannot start.

## License

[MIT](https://github.com/rupamotion/image/blob/main/LICENSE)
