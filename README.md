<div align="center">

<img src="apps/web/src/illustrations/index.svg" alt="" width="700">

# Rupamotion Image

**Tiny. Fast. Private.**<br>
Image compression and conversion that never leaves your device.

[![npm](https://img.shields.io/npm/v/@rupamotion/image)](https://www.npmjs.com/package/@rupamotion/image)
[![crates.io](https://img.shields.io/crates/v/rupamotion-image)](https://crates.io/crates/rupamotion-image)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Get started](#get-started) · [Usage](#usage) · [Formats](#formats) · [Benchmarks](#benchmarks) · [Contributing](#contributing)

</div>

Rupamotion Image makes PNG, JPEG and WebP files smaller and converts between common image formats. One Rust core powers three tools:

- **Command line**: a native program for Windows, macOS and Linux.
- **JavaScript library**: WebAssembly for browsers, Node, Deno and Bun.
- **Web app**: drop your images in and download the results. Nothing is uploaded.

## Why Rupamotion Image

- **Private.** Images are processed on your own machine. The Rust code contains no networking, and the web app's security policy stops the browser from sending data to other sites.
- **Small files.** The encoders are written for this project and [measured against the best-known tools](#benchmarks). Optimizing never returns a larger file.
- **Lossless by default.** `optimize` keeps every pixel unless you ask for lossy compression.
- **Light.** Each format is optional, so you only carry the ones you use. CI checks size limits on every pull request.
- **Robust.** No `unsafe` code, no panics allowed in library code, and size limits checked before memory is allocated.

## Get started

Try it without installing anything:

```sh
npx @rupamotion/image optimize photo.png -d small
```

This writes a smaller `small/photo.png` with exactly the same pixels. To install:

| For                     | Command                                  |
| ----------------------- | ---------------------------------------- |
| Command line, with npm  | `npm install --global @rupamotion/image` |
| Command line, with Rust | `cargo install rupamotion-image-cli`     |
| JavaScript projects     | `npm install @rupamotion/image`          |
| Rust projects           | `cargo add rupamotion-image`             |

The npm package needs Node 20 or newer and has native programs for Windows, macOS and Linux, on x64 and arm64. Building with Rust needs version 1.100 or newer. The API may change before 1.0.

## Usage

### Command line

Make files smaller:

```sh
rupa-image optimize photo.png --in-place          # same pixels, fewer bytes
rupa-image optimize photo.png --lossy -d small    # much smaller, saved in small/
rupa-image optimize photo.jpg -q 75 -d small      # choose the quality, 0 to 100
```

Convert to another format:

```sh
rupa-image convert logo.png --to webp             # lossless WebP
rupa-image convert photo.jpg --to webp -q 80      # lossy WebP
rupa-image convert scan.bmp -o scan.png           # format taken from the file name
```

Both commands accept several files at once, but not directories. Add `--effort max` to search longer for a smaller file, or `--json` for output that scripts can read.

### JavaScript

Functions take the bytes of an image file and return the new file as a `Uint8Array`.

```js
import { convert, optimize } from "@rupamotion/image";

const smaller = await optimize(pngBytes); // same pixels, fewer bytes
const lossy = await optimize(pngBytes, { quality: 80 }); // much smaller
const webp = await convert(jpegBytes, "webp", { quality: 80 });
```

See the [JavaScript guide](apps/web/src/content/docs/javascript.md) for browser examples and all options.

### Rust

```rust
use rupamotion_image::{Format, Limits, convert};

let png = convert(&bmp_bytes, Format::Png, &Limits::default())?;
```

### Guides

[Command line](apps/web/src/content/docs/cli.md) · [JavaScript](apps/web/src/content/docs/javascript.md) · [Rust](apps/web/src/content/docs/rust.md) · [Formats and quality](apps/web/src/content/docs/formats.md)

## Formats

| Format | Read | Write | Optimize | Notes                                          |
| ------ | :--: | :---: | :------: | ---------------------------------------------- |
| PNG    |  ✅  |  ✅   |    ✅    | Lossless, or lossy with up to 256 colors       |
| JPEG   |  ✅  |  ✅   |    ✅    | Baseline and progressive                       |
| WebP   |  ✅  |  ✅   |    ✅    | Lossless and lossy, no animation yet           |
| BMP    |  ✅  |  ✅   |    –     |                                                |
| QOI    |  ✅  |  ✅   |    –     |                                                |
| Netpbm |  ✅  |  ✅   |    –     | Reads PBM, PGM, PPM, PAM; writes PGM, PPM, PAM |
| TGA    |  ✅  |  ✅   |    –     | Recognized by file extension                   |

Color profiles are kept between PNG, JPEG and WebP. The other formats cannot store one, so it is dropped.

GIF is planned next, followed by ICO, TIFF, AVIF and JPEG XL. These formats and HEIF are already detected, but not read or written.

## Benchmarks

Size differences at the default effort. **Negative means our files are smaller.**

**Lossless**, compared with each tool at its strongest setting:

| Content          | PNG vs `oxipng -o max` | WebP vs libwebp `-m 6` |
| ---------------- | ---------------------: | ---------------------: |
| Photographs      |                 −0.1 % |                 +0.4 % |
| Screenshots      |                 −2.3 % |                 −1.2 % |
| Graphics         |                 −1.7 % |                 +1.0 % |
| Dithered palette |                 −0.3 % |                 −0.3 % |

**Lossy**, average size difference at equal quality on the 24 Kodak photographs:

| Compared with            | At equal SSIM | At equal PSNR |
| ------------------------ | ------------: | ------------: |
| JPEG vs mozjpeg          |        −6.1 % |       −19.8 % |
| WebP vs libwebp (`-m 4`) |        −3.7 % |        −5.0 % |

Small files take priority over speed, so some encodes take longer than with other tools. [benches/README.md](benches/README.md) has the timings, the test images, the cases where other tools win, and the scripts to reproduce every number.

## How it works

Encoders decide file size and quality, so we write our own. For complex formats such as PNG, JPEG and WebP, reading is left to well-tested Rust crates, because decoders are where most crashes and security bugs occur. Losslessly optimized files are decoded again and compared with the original before they are returned.

[docs/architecture.md](docs/architecture.md) covers the design in detail.

```
crates/        Rust core, one crate per codec, CLI and WebAssembly bindings
npm/image/     JavaScript package
apps/web/      Web app and user documentation (Astro and Svelte)
benches/       Benchmarks
fuzz/          Fuzzing targets
xtask/         Build and release tasks
docs/          Architecture, deployment and release notes for contributors
```

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md), and please follow the [code of conduct](CODE_OF_CONDUCT.md).

Found a security problem? Report it privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE)
