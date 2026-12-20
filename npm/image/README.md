# @rupamotion/image

Tiny, fast, private image compression and conversion. Runs in the browser, in Node and in your terminal. Your images never leave your device.

> **Status: early development.** Optimizes PNG (lossless or lossy), compresses JPEG, writes WebP (lossless or lossy), and converts between PNG, JPEG, WebP, BMP, QOI, Netpbm and TGA. The API will change before 1.0.

## Command line

```sh
npx @rupamotion/image optimize *.png --in-place
npx @rupamotion/image optimize *.png --lossy --out-dir small   # quality 80
npx @rupamotion/image optimize photo.png -q 90 -o photo.min.png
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
const lossy = await optimize(bytes, { mode: "lossy", quality: 80 }); // up to 256 colors
const photo = await optimize(jpegBytes, { quality: 75 }); // JPEG encoded again
const jpeg = await convert(bytes, "jpeg", { quality: 85 }); // any readable format to JPEG
const webp = await convert(bytes, "webp", { quality: 80 }); // lossy WebP; lossless without a quality
const qoi = await convert(bytes, "qoi"); // Uint8Array
const tga = await convert(tgaBytes, "bmp", { from: "tga" }); // TGA has no signature
(await formats()).filter((f) => f.encode); // what this version can write
```

`mode` is `"lossless"` (the default) or `"lossy"`; `quality` (0 to 100, default 80) implies lossy. Lossy mode reduces a PNG to at most 256 colors with adaptive dithering when the result stays at that quality, and keeps it lossless otherwise. 80 is about where photographs stop showing a difference; 100 keeps them lossless.

Writing JPEG from another format is always lossy: `quality` is the usual JPEG quality (80 when not given). Optimizing a JPEG without a quality, or converting JPEG to JPEG without one, keeps every pixel, as jpegtran does: its data is written again with Huffman tables made for it and progressive scans, and the input comes back when that is not smaller. With a quality, the JPEG is encoded again; that keeps the color profile, turns the image upright, removes Exif unless `keepMetadata`, and returns the input when the result would not be smaller.

WebP is lossless without a quality and lossy with one, where `quality` gives about the visual quality cwebp gives at the same number; transparency is kept exactly either way. Optimizing a lossless WebP codes it again without changing a pixel; optimizing a lossy one without a quality keeps its image data and drops Exif and XMP unless `keepMetadata`. Animated WebP is not supported yet. Each codec is its own WebAssembly module, loaded the first time it is needed.

Works in browsers, bundlers (Vite, webpack, Rollup), Node 20+, Deno and Bun. It runs on WebAssembly and makes no network requests.

## License

MIT
