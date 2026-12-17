# Rupamotion Image

**Tiny. Fast. Private.** Image compression and conversion that never leaves your device.

One Rust core, three ways to use it:

- **Terminal**: `npx @rupamotion/image`, a native binary for Windows, macOS and Linux
- **JavaScript**: `@rupamotion/image` on npm, WebAssembly for browsers, Node, Deno and Bun
- **Web app**: drag, drop, done, entirely in your browser

> [!WARNING]
> Early development. Conversion between BMP, QOI, Netpbm and TGA works today; PNG, JPEG, WebP and compression are being built. Nothing is stable before 1.0.

## Why

- **Private by construction.** Images are processed in memory on your machine. The CLI and core contain no networking code (enforced in CI with `cargo-deny`), and the web app ships a Content-Security-Policy that stops the browser from sending data anywhere.
- **Small.** Codecs are opt-in features, so you carry only the formats you use. Size budgets are checked on every pull request.
- **Fast.** Native code in the terminal, WebAssembly in the browser, one implementation for both.
- **Quality you can measure.** "Visually lossless" will mean a perceptual score target (SSIMULACRA2), not a guessed quality number. Output is never larger than the input.
- **Never crashes on bad input.** No `unsafe`, no panics in library code, limits checked before allocating, and fuzzing every night.

## Quick start

```sh
npx @rupamotion/image convert scan.bmp --to qoi
npx @rupamotion/image convert *.ppm --to bmp --out-dir converted
npx @rupamotion/image formats
```

```js
import { convert, detectFormat } from "@rupamotion/image";

const qoi = await convert(bytes, "qoi"); // Uint8Array
await detectFormat(bytes); // "png", "jpeg", "webp", ... or null
```

```toml
# Cargo.toml
rupamotion-image = "0.0"
```

## Formats

| Format                             |    Detect    |        Read        |  Write  |
| ---------------------------------- | :----------: | :----------------: | :-----: |
| BMP, QOI, Netpbm (PBM/PGM/PPM/PAM) |      ✅      |         ✅         |   ✅    |
| TGA                                | by extension |         ✅         |   ✅    |
| PNG, JPEG, WebP, GIF               |      ✅      |      planned       | planned |
| ICO, TIFF, AVIF, JPEG XL           |      ✅      |      planned       |  later  |
| HEIF/HEIC                          |      ✅      | under legal review |   no    |

Every encoder picks the smallest layout that keeps every pixel: gray when the image is gray, alpha only when some pixel uses it. Netpbm keeps 16-bit samples; the other formats store 8 bits.

Decoders are checked against ffmpeg, an independent implementation, on fixtures it writes, and ffmpeg must read our files back pixel for pixel. Encoders and optimizers are written in-house, since they decide quality and size. Complex decoders use well-tested, fuzzed Rust crates. [docs/architecture.md](docs/architecture.md#key-decisions) explains why.

## Repository layout

```
crates/        Rust: core, one crate per codec, CLI, WASM bindings
npm/image/     The @rupamotion/image npm package (JS API + CLI launcher)
apps/web/      Web app (Vite + Svelte), built on the npm package
fuzz/          cargo-fuzz targets
xtask/         Build and release automation (cargo xtask)
docs/          Architecture and decision records
```

See [docs/architecture.md](docs/architecture.md) for how the pieces fit.

## Contributing

Contributions are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains the setup and the rules that keep the project stable. Please report security issues privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
