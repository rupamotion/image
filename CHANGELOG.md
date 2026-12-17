# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org). Rust crates and npm packages share one version.

## Unreleased

### Added

- Project skeleton: Rust workspace, CLI, WebAssembly bindings, npm package and web app.
- Format detection from file signatures for PNG, JPEG, WebP, GIF, BMP, QOI, Netpbm, ICO, TIFF, AVIF, HEIF and JPEG XL.
- `rupa-image info` and `rupa-image formats` commands, with `--json` output.
- `detectFormat()` in `@rupamotion/image`.
- Image model with resource limits checked before allocation.
