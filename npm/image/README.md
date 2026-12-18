# @rupamotion/image

Tiny, fast, private image compression and conversion. Runs in the browser, in Node and in your terminal. Your images never leave your device.

> **Status: early development.** Optimizes PNG losslessly and converts between PNG, BMP, QOI, Netpbm and TGA; JPEG, WebP and lossy compression are coming. The API will change before 1.0.

## Command line

```sh
npx @rupamotion/image optimize *.png --in-place
npx @rupamotion/image convert scan.bmp --to png
npx @rupamotion/image convert *.ppm --to bmp --out-dir converted
npx @rupamotion/image formats
```

Or install it globally and use `rupa-image`:

```sh
npm install --global @rupamotion/image
rupa-image --help
```

npm downloads one prebuilt native binary for your platform (Windows, macOS and Linux, x64 and arm64).

## JavaScript

```js
import { convert, detectFormat, formats, optimize } from "@rupamotion/image";

const bytes = new Uint8Array(await file.arrayBuffer());
await detectFormat(bytes); // "bmp", "png", ... or null
const smaller = await optimize(bytes, { effort: "max" }); // PNG, same pixels
const qoi = await convert(bytes, "qoi"); // Uint8Array
const tga = await convert(tgaBytes, "bmp", { from: "tga" }); // TGA has no signature
(await formats()).filter((f) => f.encode); // what this version can write
```

Works in browsers, bundlers (Vite, webpack, Rollup), Node 20+, Deno and Bun. It runs on WebAssembly and makes no network requests.

## License

MIT
