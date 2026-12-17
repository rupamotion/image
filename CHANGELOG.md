# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org). Rust crates and npm packages share one version.

## Unreleased

### Added

- Read and write BMP (1/2/4/8-bit palettes, 16/24/32-bit, bit fields, RLE4/RLE8), QOI, Netpbm (PBM, PGM, PPM plain and raw, PAM, 16-bit) and TGA (true-color, gray, color-mapped, RLE). Written in-house, no dependencies.
- `rupa-image convert` with `--to`, `-o`, `--out-dir`, `--from`, `--force` and `--json`. Outputs are written atomically and never overwrite the input.
- `rupa-image formats` shows what can be read and written.
- `convert()` and `formats()` in `@rupamotion/image`.
- Web app converts dropped files between the supported formats and offers downloads.
- Pixel format conversion between 8-bit, 16-bit and float layouts, and fallible allocation throughout.
- Decoders tested against ffmpeg on 27 fixtures; encoders tested by decoding our output with ffmpeg; a mutation test runs on every platform; cargo-fuzz targets for every decoder.
- Project skeleton: Rust workspace, CLI, WebAssembly bindings, npm package and web app.
- Format detection from file signatures for PNG, JPEG, WebP, GIF, BMP, QOI, Netpbm, ICO, TIFF, AVIF, HEIF and JPEG XL.
- `rupa-image info` and `rupa-image formats` commands, with `--json` output.
- `detectFormat()` in `@rupamotion/image`.
- Image model with resource limits checked before allocation.
