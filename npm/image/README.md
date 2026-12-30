<img src="https://raw.githubusercontent.com/rupamotion/image/main/docs/brand/app-icon.svg" alt="" width="96">

# @rupamotion/image

<img src="https://raw.githubusercontent.com/rupamotion/image/main/docs/images/hero.svg" alt="" width="700">

**Tiny. Fast. Private.** Compress and convert images in the browser, in Node and in your terminal. Your images never leave your device.

**[Try it free in your browser →](https://rupamotion.com/image/)** No sign-up, no uploads, no tracking.

[Documentation](https://rupamotion.com/image/docs/) · [JavaScript guide](https://rupamotion.com/image/docs/javascript/) · [Command line guide](https://rupamotion.com/image/docs/cli/) · [GitHub](https://github.com/rupamotion/image)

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

`dispose()` frees the memory the library holds. The [API reference](https://rupamotion.com/image/docs/javascript/#api) lists every option: quality, effort, pixel limits and metadata.

With Vite, exclude the package from pre-bundling, which would separate it from its `.wasm` files:

```js
// vite.config.js
export default {
  optimizeDeps: { exclude: ["@rupamotion/image"] },
};
```

Compressing a large image blocks the thread it runs on, so [use a Web Worker](https://rupamotion.com/image/docs/javascript/#keep-the-page-responsive) in pages.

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

npm installs one native binary for your system: Windows, macOS or Linux, on x64 or arm64. The [command line guide](https://rupamotion.com/image/docs/cli/) has every option, batch work, JSON output and exit codes.

## License

[MIT](https://github.com/rupamotion/image/blob/main/LICENSE)
