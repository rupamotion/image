# Architecture

## Overview

```
                 ┌────────────────────────── crates/ (Rust) ──────────────────────────┐
                 │                                                                    │
 encoded bytes ─▶│  core ── Format::detect ── Limits ── Image ── Decoder / Encoder    │
                 │    ▲                                                               │
                 │    │   png   jpeg   webp   gif   basic   quant   metrics           │
                 │    │     └──────┴──────┴─────┴─────┘  (one crate per codec)        │
                 │    │                 │                                             │
                 │  image  (facade: public API, one Cargo feature per codec)          │
                 │    ▲           ▲                                                   │
                 └────┼───────────┼───────────────────────────────────────────────────┘
                      │           │
               cli (rupa-image)  wasm (wasm-bindgen)
                      │           │
        npm: @rupamotion/image-<platform>     npm/image: @rupamotion/image
                      │           │              ├─ index.js / node.js  (JS API, loads the WASM)
                      └─────▶ bin/rupa-image.cjs  └─ bin/rupa-image.cjs  (launches the native binary)
                                                        │
                                                  apps/web (Vite + Svelte)
```

## Crates

| Directory                           | Crate                      | Role                                                                                         |
| ----------------------------------- | -------------------------- | -------------------------------------------------------------------------------------------- |
| `crates/core`                       | `rupamotion-image-core`    | Image model, pixel formats, format detection, limits, errors, codec traits. No dependencies. |
| `crates/image`                      | `rupamotion-image`         | The crate users depend on. Re-exports core; each codec is a Cargo feature.                   |
| `crates/png`, `jpeg`, `webp`, `gif` | `rupamotion-image-*`       | One codec each. Encoders and optimizers written in-house.                                    |
| `crates/basic`                      | `rupamotion-image-basic`   | BMP, QOI, TGA, Netpbm, ICO: small formats, written entirely in-house.                        |
| `crates/quant`                      | `rupamotion-image-quant`   | Palette quantization and dithering (PNG8, GIF).                                              |
| `crates/metrics`                    | `rupamotion-image-metrics` | Perceptual metrics used to define and test "visually lossless".                              |
| `crates/cli`                        | `rupamotion-image-cli`     | The `rupa-image` binary.                                                                     |
| `crates/wasm`                       | not published              | wasm-bindgen layer, packaged into `@rupamotion/image`.                                       |

## Processing pipeline

1. **Detect** the format from the file signature (`Format::detect`), falling back to the file extension.
2. **Check limits** with the declared dimensions before any pixel memory is allocated.
3. **Decode** into an `Image`: dimensions, pixel format, ICC profile and metadata.
4. **Transform** as needed: color conversion, alpha handling, bit-depth reduction.
5. **Encode**, choosing the smallest layout that keeps every pixel (gray when possible, alpha only when used).
6. Planned: in "visually lossless" mode, search for the smallest output whose SSIMULACRA2 score stays above the target, and return the input unchanged when the result is not smaller.

The facade crate's `decode_as` and `encode` dispatch on `Format` to the codec crates enabled as Cargo features; `can_decode` and `can_encode` report what a build supports.

## Testing

- **Unit tests** in every codec cover each variant, malformed headers, truncation at every byte, and "decompression bomb" headers that must fail before allocating.
- **Fixtures** (`tests/fixtures`) are written by ffmpeg; our decoder must produce the pixels ffmpeg decodes from the same file.
- **Interop** (`crates/image/tests/interop.rs`): ffmpeg must decode our encoders' output to exactly our pixels.
- **Mutation test** (`crates/image/tests/robustness.rs`): corrupted fixtures must never panic any decoder, and any image a decoder accepts must round trip through every encoder.
- **cargo-fuzz** (`fuzz/`): the same properties, explored nightly by libFuzzer.

## Design rules

- **Errors, never panics.** Malformed input is an `Error`. Clippy denies `unwrap`, indexing and unchecked arithmetic in library code.
- **No `unsafe`** anywhere in the workspace.
- **No I/O in the core.** Crates take and return bytes. Files are the CLI's job, and networking is banned (`deny.toml`).
- **Features cut size.** Each codec is optional, so a WASM build that only needs PNG carries only PNG.
- **One version for everything.** Crates and npm packages are released together (`cargo xtask version`).

## Distribution

- **npm**: `@rupamotion/image` contains the JS API with the WASM module, plus a launcher for the native CLI, which npm installs from one platform package.
- **crates.io**: `rupamotion-image` for libraries, `rupamotion-image-cli` for `cargo install`.
- **GitHub releases**: CLI archives for every platform, with SHA-256 checksums.

## Key decisions

- **Own encoders, tested decoders.** Encoders, optimizers, quantization and metrics are written in-house, because they decide quality and size. Decoders for complex formats (JPEG, WebP, AVIF, JPEG XL, TIFF) use well-tested, fuzzed, pure-Rust crates: a decoder only reads pixels, and image decoders are where crashes and security bugs concentrate. Simple formats (BMP, QOI, TGA, Netpbm, ICO, GIF) are written in-house, decoders included. Every codec sits behind the `Decoder` / `Encoder` traits, so a dependency can be replaced later without changing callers.
- **One npm package.** `@rupamotion/image` holds the JS API and a CLI launcher. Native binaries live in `@rupamotion/image-<platform>` packages, declared as `optionalDependencies` with `os`, `cpu` and `libc`, so npm installs only the matching one (the pattern esbuild, SWC and oxc use). The list is added at release time by `cargo xtask npm-prepare`. `RUPA_IMAGE_BINARY` overrides the binary path.
- **Minimal dependencies.** Core crates have none. The CLI parses arguments with `lexopt` instead of clap to keep the binary small. A new dependency needs a reason in its pull request and must pass `cargo deny check`. Build tooling (`xtask`) may use convenient crates, since it never ships.
- **JS tooling from oxc.** `oxlint` lints and `oxfmt` formats JavaScript and TypeScript (`pnpm lint`, `pnpm format`). oxfmt is not 1.0 yet, so formatter updates go in their own pull request.
