# Rupamotion Image

**Tiny. Fast. Private.** Image compression and conversion that never leaves your device.

One Rust core, three ways to use it:

- **Terminal**: `npx @rupamotion/image`, a native binary for Windows, macOS and Linux
- **JavaScript**: `@rupamotion/image` on npm, WebAssembly for browsers, Node, Deno and Bun
- **Web app**: drag, drop, done, entirely in your browser; one page per task, with a ZIP download for several files

> [!WARNING]
> Early development. PNG optimization (lossless and lossy), JPEG compression, WebP (lossless and lossy), and conversion between PNG, JPEG, WebP, BMP, QOI, Netpbm and TGA work today. Nothing is stable before 1.0.

## Why

- **Private by construction.** Images are processed in memory on your machine. The CLI and core contain no networking code (enforced in CI with `cargo-deny`), and the web app ships a Content-Security-Policy that stops the browser from sending data anywhere.
- **Small.** Codecs are opt-in features, so you carry only the formats you use. Size budgets are checked on every pull request.
- **Fast.** Native code in the terminal, WebAssembly in the browser, one implementation for both.
- **Quality you can measure.** "Visually lossless" will mean a perceptual score target (SSIMULACRA2), not a guessed quality number. Output is never larger than the input.
- **Never crashes on bad input.** No `unsafe`, no panics in library code, limits checked before allocating, and fuzzing every night.

## Quick start

```sh
npx @rupamotion/image optimize *.png --in-place     # smaller, identical pixels
npx @rupamotion/image optimize *.png --lossy -d small   # about a third of the size, quality 80
npx @rupamotion/image optimize *.jpg --in-place     # JPEG too: smaller, identical pixels
npx @rupamotion/image optimize *.jpg -q 75 -d small     # JPEG encoded again at quality 75
npx @rupamotion/image convert *.jpg --to webp -q 80     # lossy WebP, about cwebp's quality 80
npx @rupamotion/image convert logo.png --to webp        # lossless WebP, identical pixels
npx @rupamotion/image convert scan.bmp --to png
npx @rupamotion/image convert *.ppm --to bmp --out-dir converted
npx @rupamotion/image formats
```

```js
import { convert, detectFormat, optimize } from "@rupamotion/image";

const smaller = await optimize(pngBytes); // same pixels, fewer bytes
const tiny = await optimize(pngBytes, { mode: "lossy", quality: 80 }); // up to 256 colors
const png = await convert(bmpBytes, "png"); // Uint8Array
const webp = await convert(jpegBytes, "webp", { quality: 80 }); // lossy WebP
await detectFormat(bytes); // "png", "jpeg", "webp", ... or null
```

```toml
# Cargo.toml
rupamotion-image = "0.0"
```

## Formats

| Format                             |    Detect    |        Read        |    Write    |
| ---------------------------------- | :----------: | :----------------: | :---------: |
| PNG (lossless and lossy optimizer) |      ✅      |         ✅         |     ✅      |
| JPEG (baseline and progressive)    |      ✅      |         ✅         |     ✅      |
| BMP, QOI                           |      ✅      |         ✅         |     ✅      |
| Netpbm (PBM/PGM/PPM/PAM)           |      ✅      |         ✅         | PGM/PPM/PAM |
| TGA                                | by extension |         ✅         |     ✅      |
| WebP (lossless and lossy)          |      ✅      |         ✅         |     ✅      |
| GIF                                |      ✅      |      planned       |   planned   |
| ICO, TIFF, AVIF, JPEG XL           |      ✅      |      planned       |    later    |
| HEIF/HEIC                          |      ✅      | under legal review |     no      |

Every encoder picks the smallest layout that keeps every pixel: gray when the image is gray, alpha only when some pixel uses it. PNG goes further: palettes, 1/2/4-bit depths, color-key transparency, several filter strategies, and our own DEFLATE encoder with near-optimal parsing. PNG and Netpbm keep 16-bit samples; the other formats store 8 bits.

Lossy PNG (`--lossy`, `--quality`, `mode: "lossy"`) reduces the image to a palette of at most 256 colors with adaptive dithering, chosen and checked against a quality target; images that cannot reach it stay lossless, and lossy output is never larger than lossless.

JPEG output uses quantization tables of our own, trellis quantization, Huffman tables made for each image, 4:2:0 chroma and progressive scans where they are smaller. Quality numbers (80 by default) give about the visual quality mozjpeg gives at the same number, and on the Kodak photographs our files are smaller than mozjpeg's at equal quality by SSIM, PSNR, VMAF and XPSNR alike. Optimizing a JPEG without a quality changes no pixel, as jpegtran does: its coefficients are read by our own code and written again with Huffman tables made for them and progressive scans searched for them, 2–6 % smaller for typical camera and libjpeg files and still 0.1–2.5 % smaller for mozjpeg's own, and every result is decoded and compared with the original. Recompressing it at a quality keeps its color profile, turns it upright, removes camera metadata unless asked, and never returns a larger file. Decoding uses the zune-jpeg crate.

Lossless PNG output is smaller than `oxipng -o max`'s, already at the default effort, on each kind of content in our benchmark of real photos, screenshots, graphics and dithered palettes, and lossy output beats a popular web service on size and measured quality for the photograph we tried: see [benches/README.md](benches/README.md) for numbers and how to reproduce them. Everything, including the quantizer and the DEFLATE encoder, is our own code under the MIT license.

WebP output comes from two encoders of our own. Lossless WebP keeps every pixel, the color of fully transparent ones included, and is 27 % smaller than the PNG files of our photographs and 65 % smaller on screenshots; it is smaller than the smallest files cwebp makes (`-m 6`) on screenshots and dithered palettes and within 0.4 % on photographs, in under a quarter of the time. Lossy WebP is smaller than cwebp's default (`-m 4`) at equal quality on the Kodak photographs: 3.7 % at equal SSIM and 5.0 % at equal PSNR (BD-rates), with quality numbers that mean about what they mean in cwebp and transparency stored losslessly. Optimizing a lossless WebP codes it again without changing a pixel; a lossy one keeps its image data and loses metadata unless asked. Decoding uses the image-webp crate.

Decoders are checked against ffmpeg, an independent implementation, on fixtures it writes, and ffmpeg must read our files back pixel for pixel. Encoders and optimizers are written in-house, since they decide quality and size. Complex decoders use well-tested, fuzzed Rust crates. [docs/architecture.md](docs/architecture.md#key-decisions) explains why.

## Repository layout

```
crates/        Rust: core, one crate per codec, CLI, WASM bindings
npm/image/     The @rupamotion/image npm package (JS API + CLI launcher)
apps/web/      Web app (Astro + Svelte, static), built on the npm package
fuzz/          cargo-fuzz targets
xtask/         Build and release automation (cargo xtask)
docs/          Architecture and decision records
```

See [docs/architecture.md](docs/architecture.md) for how the pieces fit.

## Contributing

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains the setup and the rules that keep the project stable. Please report security issues privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
