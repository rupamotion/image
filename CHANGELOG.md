# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org). Rust crates and npm packages share one version.

## Unreleased

### Added

- One WebAssembly module per codec group in `@rupamotion/image`, each loaded the first time a format needs it: a page that only handles PNG loads 174 KiB (gzip) instead of 189 KiB, and BMP, QOI, Netpbm and TGA need only a 32 KiB module. Converting between formats of two modules passes raw pixels between them. `formats()` and `version()` load no module at all.
- Web app preview: a Preview button on every result opens a modal that compares the original and the output with a divider moved by its center handle (mouse, touch or arrow keys), zoom in and out (buttons, wheel, `+`/`-`), zoom to fit (the default, `0`) and dragging when zoomed past the view. A single dropped file opens its preview when it is done. Formats browsers cannot show (QOI, Netpbm, TGA) are previewed through a quick PNG conversion.
- Web app built with Astro as static pages for search engines and sharing: the tool is a Svelte island, with pages for lossless PNG compression, lossy PNG and conversion; titles, descriptions, Open Graph, structured data, `robots.txt`, and a canonical URL and sitemap when `SITE` is set at build time. The Content-Security-Policy keeps the page from sending data anywhere, now with hashes for Astro's inline scripts and styles. Deploys to Cloudflare Workers static assets (`wrangler.jsonc`) with security and cache headers in `public/_headers`.
- Lossy PNG: `--lossy` and `--quality <0-100>` in the CLI, `mode: "lossy"` and `quality` in `@rupamotion/image`, `quality` in `EncodeOptions` and `OptimizeOptions`, and a Lossless/Lossy switch with a quality slider in the web app. An in-house quantizer (variance-based median cut weighted toward smooth areas, k-means refinement, serpentine Floyd–Steinberg dithering that backs off on texture and for tiny errors) picks the smallest palette that meets the quality, measured as PSNR after a 2×2 blur; below it the image stays lossless, and lossy output is never larger than lossless.
- PNG palettes ordered by which colors touch, for dithered and photographic images: Zeng et al.'s greedy order with each color inserted where it costs least and refined by swaps (after Pinho et al.), and Zeng's original order. Output is deterministic: the same input and options always give the same bytes.
- PNG filter strategy Refine at default and max effort: starts from BigEnt's per-row choices and takes, per row, the filter with which it and the rows around it compress smallest. Unlike brute force it does not settle on one filter for a whole photograph after a flat top.
- PNG size estimates take more, smaller samples (more on large images), split them into blocks as the final compression does, and settle close calls on large streams with a quick full compression, so screenshots and mixed-filter streams are ranked right.
- Faster PNG optimization with byte-identical output: on the real corpus, default effort takes about 45 % less time on photographs and dithered palettes, and `max` 45–65 % less. Block sizes are priced from symbol counts without building codes (package-merge without a tree, or a plain Huffman code where no length exceeds the limit) and each candidate block once; the two parse models run on idle cores; each trial is estimated as soon as its filters are chosen and no stream twice; Refine scores each row's five candidates at once on a crew of threads (`parallel::lockstep`); match-finder tables are reused; pixels are mapped to palette indexes once; and trials that filter alike are compressed once.
- A real-content PNG benchmark corpus (`benches/corpus.sh`: the Kodak photographs, rendered screenshots, graphics with alpha and dithered palettes) and `benches/png.sh --real`. On it, default effort is smaller than `oxipng -o max` for every kind of content.
- Near-optimal DEFLATE parses from two starting models (fixed code and raw byte statistics) and keeps the one that costs less once split into blocks; the 3-byte match table has 2^18 entries. Together these make photographs and dithered palettes compress smaller than with libdeflate's level 12.
- Lossless PNG optimizer: `rupa-image optimize`, `optimize()` in `@rupamotion/image`, and PNG to PNG in the web app. Pixels are kept exactly and verified by decoding every result; color profile, gamma and resolution chunks are kept, metadata is stripped unless `--keep-metadata`; output is never larger than the input.
- PNG encoder with lossless reductions (gray at 1/2/4/8/16 bits, palettes ordered for compression, `tRNS` color keys, alpha only when used), seven filter strategies tried in parallel, and effort levels `fast`, `default` and `max`.
- In-house DEFLATE/zlib encoder: lazy matching, and near-optimal parsing with a binary-tree match finder (4-byte hash tree plus a 3-byte table) and an iterated bit-cost model; optimal length-limited Huffman codes (package-merge); top-down block splitting and cross-chunk merging by Huffman cost. Large inputs are parsed in chunks on all cores, each primed with the window before it, with output independent of the thread count.
- PNG filter strategies Bigrams, BigEnt and Brute in addition to MinSum, Entropy and the five fixed filters. Each layout is filtered five ways once and strategies only choose per row; Brute scores rows by matching its context once per row. Candidates are ranked by a sampled light optimal parse (which orders them as the final compression does), layouts far behind the best are dropped after one trial, identical filtered streams are estimated once, and the best candidate per layout gets the final compression.
- Each layout's five filter types are computed on separate cores.
- Near-optimal parsing searches 256 tree nodes per position at both PNG efforts, with up to five cost-model passes. Size estimates scale only the coded data and count one block header, and layouts whose estimates tie within 1 % all get the final compression.
- Parallel work without dependencies: nested work shares one thread budget across all cores and picks up cores as they free up. The parser's cost relaxation is written to compile to SIMD, and cost-model passes stop once they stop improving.
- PNG decoding through the `png` crate. Animated PNGs are refused by the optimizer rather than flattened.
- `--effort` for `convert` and `optimize`; `can_optimize`, `encode_with` and `optimize` in the Rust API.
- 17 PNG fixtures (ffmpeg plus hand-made interlaced, 2/4-bit and `tRNS` cases), PNG in the interop and mutation tests, and fuzz targets for PNG decoding, optimization and DEFLATE round trips.
- `benches/png.sh`: reproducible comparison with oxipng.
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
