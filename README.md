<div align="center">

<img src="https://raw.githubusercontent.com/rupamotion/image/main/docs/brand/app-icon.svg" alt="" width="96">

# Rupamotion Image

**Tiny. Fast. Private.**<br>
Make images smaller and convert them, without sending them anywhere.

<img src="https://raw.githubusercontent.com/rupamotion/image/main/docs/images/hero.svg" alt="" width="700">

### [Try it free in your browser →](https://rupamotion.com/image/)

No sign-up · No uploads · No tracking

[![npm](https://img.shields.io/npm/v/@rupamotion/image)](https://www.npmjs.com/package/@rupamotion/image)
[![crates.io](https://img.shields.io/crates/v/rupamotion-image)](https://crates.io/crates/rupamotion-image)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Web app](https://rupamotion.com/image/) · [Documentation](https://rupamotion.com/image/docs/) · [Benchmarks](#benchmarks) · [Contributing](#contributing)

</div>

Rupamotion Image makes PNG, JPEG and WebP files smaller and converts between common image formats. One Rust core powers four tools:

| Use it                  | Start with                                            | Guide                                                       |
| ----------------------- | ----------------------------------------------------- | ----------------------------------------------------------- |
| **In the browser**      | [rupamotion.com/image](https://rupamotion.com/image/) | Drop your images in and download the results                |
| **On the command line** | `npx @rupamotion/image optimize photo.png -d small`   | [Command line](https://rupamotion.com/image/docs/cli/)      |
| **In JavaScript**       | `npm install @rupamotion/image`                       | [JavaScript](https://rupamotion.com/image/docs/javascript/) |
| **In Rust**             | `cargo add rupamotion-image`                          | [Rust](https://rupamotion.com/image/docs/rust/)             |

## Why Rupamotion Image

- **Private.** Images are processed on your own machine. The Rust code contains no networking, and the web app's security policy stops the browser from sending data to other sites.
- **Small files.** The encoders are written for this project and [measured against the best-known tools](#benchmarks). Optimizing never returns a larger file.
- **Lossless by default.** Optimizing on the command line or in code keeps every pixel unless you ask for lossy compression.
- **Light.** Each format is optional, so you only carry the ones you use. CI checks size limits on every pull request.
- **Robust.** No `unsafe` code, no panics allowed in library code, and size limits checked before memory is allocated.

## Quick look

On the command line:

```sh
npm install --global @rupamotion/image            # or: cargo install rupamotion-image-cli

rupa-image optimize photo.png -d small            # same pixels, fewer bytes
rupa-image optimize photo.jpg -q 75 -d small      # choose the quality, 0 to 100
rupa-image convert photo.jpg --to webp -q 80      # another format
```

In JavaScript, in browsers, Node, Deno and Bun:

```js
import { convert, optimize } from "@rupamotion/image";

const smaller = await optimize(pngBytes); // same pixels, fewer bytes
const webp = await convert(jpegBytes, "webp", { quality: 80 });
```

In Rust:

```rust
use rupamotion_image::{Format, Limits, convert};

let png = convert(&bmp_bytes, Format::Png, &Limits::default())?;
```

The npm package needs Node 20 or newer and has native programs for Windows, macOS and Linux, on x64 and arm64. Building with Rust needs version 1.100 or newer. The API may change before 1.0.

**Everything else is in the [documentation](https://rupamotion.com/image/docs/):** all options, browser examples, batch work and scripts, [formats and quality](https://rupamotion.com/image/docs/formats/).

## Formats

- **Optimize, read and write:** PNG, JPEG, WebP
- **Read and write:** BMP, QOI, Netpbm, TGA

GIF is planned next, followed by ICO, TIFF, AVIF and JPEG XL. [What each format can do](https://rupamotion.com/image/docs/formats/) covers lossless and lossy modes, quality and metadata.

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
