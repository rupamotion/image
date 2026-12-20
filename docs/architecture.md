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
                      │           │              ├─ index.js / node.js  (JS API, loads WASM per codec)
                      └─────▶ bin/rupa-image.cjs  └─ bin/rupa-image.cjs  (launches the native binary)
                                                        │
                                                  apps/web (Astro + Svelte)
```

## Crates

| Directory        | Crate                      | Role                                                                                               |
| ---------------- | -------------------------- | -------------------------------------------------------------------------------------------------- |
| `crates/core`    | `rupamotion-image-core`    | Image model, pixel formats, format detection, limits, errors, codec traits. No dependencies.       |
| `crates/image`   | `rupamotion-image`         | The crate users depend on. Re-exports core; each codec is a Cargo feature.                         |
| `crates/png`     | `rupamotion-image-png`     | PNG encoder and lossless optimizer, with its own DEFLATE encoder. Decodes through the `png` crate. |
| `crates/jpeg`    | `rupamotion-image-jpeg`    | JPEG encoder, baseline and progressive. Decodes through the `zune-jpeg` crate.                     |
| `crates/webp`    | `rupamotion-image-webp`    | WebP encoders, lossless (VP8L) and lossy (VP8, alpha in VP8L). Decodes through `image-webp`.       |
| `crates/gif`     | `rupamotion-image-gif`     | GIF codec, to come. Encoder and decoder written in-house.                                          |
| `crates/basic`   | `rupamotion-image-basic`   | BMP, QOI, TGA, Netpbm, ICO: small formats, written entirely in-house.                              |
| `crates/quant`   | `rupamotion-image-quant`   | Palette quantization and dithering (PNG8, GIF).                                                    |
| `crates/metrics` | `rupamotion-image-metrics` | SSIM (as ffmpeg computes it) and PSNR, used to tune JPEG; perceptual metrics to come.              |
| `crates/cli`     | `rupamotion-image-cli`     | The `rupa-image` binary.                                                                           |
| `crates/wasm`    | not published              | wasm-bindgen layer, built once per codec group into the modules of `@rupamotion/image`.            |

## Processing pipeline

1. **Detect** the format from the file signature (`Format::detect`), falling back to the file extension.
2. **Check limits** with the declared dimensions before any pixel memory is allocated.
3. **Decode** into an `Image`: dimensions, pixel format, ICC profile and metadata.
4. **Transform** as needed: color conversion, alpha handling, bit-depth reduction.
5. **Encode**, choosing the smallest layout that keeps every pixel (gray when possible, alpha only when used).
6. Planned: in "visually lossless" mode, search for the smallest output whose SSIMULACRA2 score stays above the target, and return the input unchanged when the result is not smaller.

The facade crate's `decode_as` and `encode` dispatch on `Format` to the codec crates enabled as Cargo features; `can_decode` and `can_encode` report what a build supports.

## PNG optimization

1. **Analyze** the pixels once: whether 8 bits suffice, whether the image is gray, whether alpha is absent, a single color key, or needed, and the distinct colors if there are 256 or fewer, with each pixel's index among them: palette layouts, touch counts and scanlines then only reorder those indexes.
2. **Plan** lossless layouts: gray at the smallest exact bit depth, palettes (by frequency, by luminance with translucent entries first so `tRNS` stays short, and by which colors touch, which suits dithered and photographic palettes: `crates/png/src/reindex.rs` builds Zeng et al.'s greedy order twice, once inserting each color wherever it adds least to the sum of touch counts times index distance and then swapping entries up to 16 apart while that sum falls (after Pinho et al.), and once in Zeng's original way, at either end; each wins on some dithering patterns), RGB/RGBA, with a `tRNS` color key where it replaces an alpha channel. An ICC profile pins the color class, since a profile describes either gray or RGB data.
3. **Trial**: each layout is filtered with all five filter types once; strategies then only choose a filter per row: the five fixed filters, minimum sum of absolute differences, minimum entropy, fewest distinct byte pairs (Bigrams), lowest byte-pair entropy (BigEnt), Refine, and, at max effort, per-row brute force (the entropy of a greedy parse of the previous rows plus the candidate, with the previous rows matched once per row). Brute force can settle on one filter for a whole photograph after a flat sky at the top, because the rows it compares against are its own earlier choices; Refine starts from BigEnt's choices instead and takes, per row, the filter with which the three rows before it (as refined) and the two after it (as BigEnt chose) compress smallest, so the rows ahead pull it out of such a rut. Large images are refined in bands on all cores, each warmed up on a few rows before it; within a band, rows are refined in order, and each row's five candidates are scored at once on idle cores by a crew of threads kept for the whole band (`parallel::lockstep`), each from its own copy of the row's context. Refine starts from the BigEnt trial's choices. Choices are made once per trial and kept. Trials with the same per-row choices are estimated once, in any round, and each trial is estimated as soon as its filters are chosen, so cheap trials are estimated while Refine is still choosing. Each layout is first estimated with an unfiltered and a MinSum trial, and layouts more than 25 % behind the best are dropped. The rest are ranked by a light near-optimal parse of evenly spread samples (at least 24 of 16 KiB, and at least 1/16 of a large stream), the samples of each trial sharing the cores: unlike lazy matching, it orders candidates the way the final compression will. Many small samples weigh a screenshot's flat areas and text more fairly than a few large ones, and each sample is split into blocks as the final compression would split it, since rows filtered different ways change the statistics along the stream.
4. **Final**: the best trial of each of the top layouts (one at default effort, three at max, plus any layout estimated within 1 % of the best) is compressed with near-optimal parsing; sizes include the `PLTE`/`tRNS` chunks, and trials that filter alike are compressed once. Other trials within 1 % join them where that is cheap (streams up to 1 MiB) or at max effort. Where the samples cover less than a quarter of a stream, the estimate is less sure still: on screenshots, filter choices 1–2 % apart in the samples can be 10 % apart in full, because rows repeat far apart. There the trials within 2 % of the best get a quick lazy compression of the whole stream, which replaces the estimate's pick when it is clearly (1 %) smaller. Estimates scale only the coded data of their samples and add one block header, since on very compressible images per-sample headers would outweigh the data.
5. **Self-check**: the result is decoded by the `png` crate and compared with the input pixels before it is returned. The optimizer returns the input if the result is not smaller.

**Lossy mode** (`crates/png/src/lossy.rs`) runs before step 1 and hands the steps above a palette image, which they store exactly. Colors are compared premultiplied by alpha with channel weights for how much the eye notices them. A histogram pools colors at 5 bits per channel, weighted toward smooth areas (where steps between palette colors show) over busy ones; a variance-based median cut picks the palette and k-means refines it. Pixels are mapped with serpentine Floyd–Steinberg dithering that fades out on texture, where noise would only cost bytes, and skips errors too small to matter, which would only make smooth areas flicker between two nearly equal colors. Quality is PSNR after a 2×2 blur, so a dither pattern counts the way the eye averages it; 80 is 38.5 dB, 100 is 42.5 dB. The palette is halved (256, 128, … 16 colors) while the quality holds; when even 256 colors miss it, the image stays lossless. A quick lossless encode guards the other side: if it is smaller than the lossy result (smooth synthetic images can be), the full lossless encode runs and the smallest file wins.

The DEFLATE encoder (`crates/png/src/deflate.rs`) finds matches with hash chains (fast levels) or a binary tree (optimal levels), then runs a shortest-path search over every literal and match length under a bit-cost model, refined over several passes from the previous pass's statistics until a pass no longer helps. Each chunk is parsed from two starting models (on two cores where one is idle), the fixed code and literal costs from the chunk's raw byte counts, because the iteration settles on different parses: the literal-heavy one often wins once blocks get their own codes (photographs, dithered palettes), and the cheaper of the two after block splitting is kept. A 2^18-entry table finds the nearest 3-byte match, which photographs use far more than 2^15 entries could serve. The relaxation over match lengths, the hottest loop, uses unconditional minimum and masked stores so that it compiles to SIMD. Optimal levels parse 128 KiB chunks on all cores (`crates/png/src/parallel.rs` runs work on a shared thread budget, so nested parallel work never oversubscribes the cores and picks up cores other work frees); each chunk's match finder is first primed with the 32 KiB before it, so the result equals a sequential parse and does not depend on the number of threads. The tokens are split into blocks top-down wherever a new Huffman code pays for its header, and neighboring blocks are merged when one code serves both better. Splitting prices many candidate blocks, so a block's size comes from its symbol counts alone, without building its codes, and each range is priced once; match-finder tables are reused rather than allocated per chunk or sample. Each block is written stored, fixed or dynamic, whichever is smallest, with optimal length-limited Huffman codes from package-merge. Package-merge needs no tree: the leaves chosen at each level are always the lightest, so a leaf's length is the number of levels that choose it; where a plain Huffman code (built in linear time from the sorted weights, leaves first on ties as in package-merge) keeps every length within the limit, it is used directly: a test checks that it gives package-merge's lengths on thousands of frequency sets.

## JPEG encoding

`crates/jpeg` writes JPEG with in-house code from the color transform to the bit stream:

1. **Prepare**: transparent pixels are blended over white (JPEG has no alpha), deeper samples rounded to 8 bits. Images whose pixels are all gray get one component; others become YCbCr (JFIF, BT.601 full range) with Cb and Cr averaged over 2×2 pixels (4:2:0, centered as JFIF places chroma). Planes are padded to whole MCUs by repeating the last row and column.
2. **Transform and quantize**: a separable 8×8 DCT in `f32`, scaled as T.81 defines it, then quantization with tables of our own (`crates/jpeg/src/quant.rs`). The Annex K example tables of T.81 quantize high frequencies very coarsely; ours follow `base · (1 + a · rᵖ)` with `r` the distance from DC, much flatter, with the parameters tuned on half the Kodak photographs for the smallest files at equal SSIM and PSNR and checked on the other half and with VMAF and XPSNR (`crates/jpeg/src/tuning.rs`, an ignored test). Quality numbers are mapped onto the IJG scaling of these tables so that each gives about the mean SSIM mozjpeg gives at the same number. Coefficients are then chosen by trellis quantization (`crates/jpeg/src/trellis.rs`): rounding each on its own minimizes error alone, while lowering a value or dropping a lone small coefficient can save more bits than it costs, so a shortest path over the block's run-length symbols minimizes `distortion + λ · bits` (distortion in squared quantization steps, bits from the image's own symbol statistics, two passes). `fast` effort rounds instead.
3. **Code**: Huffman tables are built for each image from its symbol counts with package-merge (at most 16 bits, never an all-ones code: a pseudo-symbol of the lowest weight takes it). Statistics follow the same scan order as the coding, since DC values are coded as differences. At default effort and above, three progressive scan scripts are coded as well, each scan with tables of its own, and the smallest of the four files is kept: the IJG default with successive approximation, spectral selection alone, and a script searched for the image (`Frame::searched_script` in `crates/jpeg/src/frame.rs`). A scan's size depends only on its own coefficients, so the search prices each choice by the bits its scans would take with tables made for them (`scan_bits` in `crates/jpeg/src/progressive.rs`): DC interleaved or per component, whole or with a refinement bit; for each component, its AC band whole or split at one of a few points, and sent at point transform 0, 1 or 2 followed by refinement scans. Progressive scripts decode to exactly the baseline file's pixels, and our own reader gets back the coefficients written (tested).
4. **Metadata**: recompressing a JPEG keeps its ICC profile (reassembled from `APP2` chunks) and turns the pixels upright by the Exif orientation; Exif (with the orientation reset), XMP and comments are kept only with `keep_metadata`. If the new file is not smaller, the input is returned.

## Lossless JPEG optimization

Without a quality, `optimize` makes a JPEG smaller without changing a pixel, as jpegtran does:

1. **Read coefficients** with our own parser (`crates/jpeg/src/coefficients.rs`): baseline, extended and progressive Huffman-coded frames of 8-bit samples, any sampling of 1 to 4 components, restart intervals, successive approximation. Arithmetic coding, 12-bit and lossless frames are not rewritten (the input is returned). Limits are checked before the blocks are allocated, and values and table references are validated.
2. **Write again** through the same `Frame` writer as the encoder, keeping component ids, sampling and quantization tables: the smallest of a sequential file and the three progressive scripts, all with Huffman tables made for the coefficients. Restart markers are not written again: they only let a decoder resume after damaged data, and cost bytes.
3. **Metadata**: JFIF, the ICC profile and the Adobe marker (which says whether the components are YCbCr, RGB or YCCK) are kept, since they decide how the pixels look. Exif, XMP, comments and other application data are kept only with `keep_metadata`; without it, an orientation other than upright is kept alone in a minimal Exif, because the stored pixels are not turned.
4. **Self-check**: the original and the result are decoded by `zune-jpeg` and compared; the input is returned if they differ or if the result is not smaller. Lossy mode returns the smaller of this and the file encoded again at the quality.

Decoding goes through `zune-jpeg`, which is actively fuzzed; `jpeg-decoder` would give a WebAssembly module half the size, but panics on some malformed files (a baseline frame of two components), and a panic aborts the process. JFIF places subsampled chroma between the samples it covers; ffmpeg places it as MPEG video does, half a chroma sample to the left, so ffmpeg's and libjpeg's decodes of the same 4:2:0 file differ slightly (the fixtures and interop tests allow for that).

## WebP encoding

`crates/webp` writes both kinds of WebP with in-house code; `image-webp` (the decoder of the `image` crate, fuzzed upstream) reads them.

**Lossless** (`crates/webp/src/lossless/`, VP8L):

1. **Plans**: a palette (color indexing, pixels packed 2, 4 or 8 to a byte when there are at most 16 colors) when there are at most 256 colors; spatial prediction after subtracting green, with a cross-color transform; green subtracted alone; and the pixels as they are. The last two win on screenshots and flat graphics, where prediction breaks up the repeated shapes copies would find. Predictor tiles are as small as a bounded tile count allows (4×4 pixels for small images). Each plan is coded in full, on its own core, and the smallest stream wins; `max` also tries larger tiles and prediction without subtracting green, and `fast` codes only the palette or, without one, prediction and the plain pixels. Predicting palette indexes (with the palette ordered so that touching colors get nearby indexes) was tried and never won.
2. **Transforms** are chosen per tile: of the 14 predictors, the one that adds the fewest bits to the entropy of the residuals chosen so far (per channel); for cross-color, green-to-red for the red residuals, then green-to-blue and red-to-blue for the blue ones, by a coarse search refined in halving steps.
3. **Copies**: hash chains over pairs of pixels, plus the pixel to the left and the one above, which the 2D distance codes make cheap; a match longer than 64 pixels carries on to the next pixel without a search. The color cache size (none, or 2 to 1024 entries) is the one whose estimated cost is lowest on a greedy parse; since every pixel enters the cache in order, whether a pixel hits it does not depend on the parse.
4. **Parse**: a shortest path over the pixels, each step a literal, a cache hit or a copy from the longest match, the pixel to the left or the one above, at every length up to 16 and at the last length of each length code beyond (lengths within a code cost the same). Costs come from the symbols of the parse before, for two rounds (three at `max`) while a round helps.
5. **Codes**: one histogram per tile, clustered (tiles with similar entropy start together, then random and finally exhaustive pairwise merges while a merge saves bits, then each tile goes to the cluster that codes it best); the image is written with one group of codes or with meta codes per tile, whichever is smaller, at a few tile sizes. Prefix codes are length-limited by package-merge (shared code with the PNG crate, copied so neither depends on the other) and their lengths are run-length coded, trailing zeros trimmed where that is shorter.
6. **Self-check**: the file is decoded and must give back every pixel, including the color of fully transparent ones.

**Lossy** (`crates/webp/src/lossy/`, VP8 key frame):

1. **Color**: RGB to YUV 4:2:0 with libwebp's BT.601 matrix, chroma averaged over 2×2 pixels; planes padded to whole macroblocks by repeating edges. Alpha goes into an `ALPH` chunk, coded by the lossless encoder (alpha in the green channel), so it stays exact.
2. **Segments**: each macroblock's activity is the log of the mean magnitude of its luma AC coefficients; k-means puts the macroblocks into four segments, and each segment's quantizer step follows its activity (`step · 2^(0.25 · (activity − mean))`): finer in smooth areas, where loss shows, coarser in texture, which hides it. This is what makes files smaller at equal SSIM; it costs a little at equal PSNR.
3. **Modes**: every macroblock is predicted as the decoder will predict it, from reconstructed pixels (prediction in `predict.rs` mirrors the decoder, edges and above-right pixels included). The four 16×16 modes and, block by block, the ten 4×4 modes (six at `fast`) are each transformed, quantized with a dead zone, reconstructed and scored as squared error plus λ times their bits (mode bits from the fixed key frame probabilities with their contexts, token bits from the token probabilities and the neighbors' coefficient flags), with λ proportional to the square of the segment's AC step. The four chroma modes are chosen the same way. A trellis search for the levels was tried and dropped: it lowered the squared error per byte but lost on SSIM.
4. **Two passes**: the second pass decides again with token probabilities fitted to the first, so mode decisions price tokens as they will be coded. Token probabilities are then fitted to the frame and each written only where the update pays for its header bits; macroblocks without coefficients are flagged skipped.
5. **Loop filter**: the filter level does not change any coded data, so the frame is written with a few levels per segment (proportional to each segment's quantizer index), decoded, and the one with the best SSIM against the original is kept.
6. **Quality**: the quantizer index for a quality is computed as cwebp computes it, so a quality gives about the visual quality cwebp gives at the same number.

**Optimizing** a WebP without a quality keeps every pixel: a lossless file is coded again; a lossy file keeps its VP8 data in a new container that drops Exif and XMP (unless kept), keeps the color profile, and codes the alpha plane again when that is smaller, and the result must decode to the same pixels. With a quality, the file is also encoded again lossily, and the smallest result wins. The input comes back when nothing is smaller.

## Testing

- **Unit tests** in every codec cover each variant, malformed headers, truncation at every byte, and "decompression bomb" headers that must fail before allocating.
- **Fixtures** (`tests/fixtures`) are written by ffmpeg, plus hand-made PNG edge cases, JPEG variants written by libjpeg through Pillow (progressive, restart markers, gray, CMYK) and WebP files written by libwebp through ffmpeg; our decoder must produce the pixels ffmpeg decodes from the same file (JPEG and lossy WebP within a tolerance, since ffmpeg places or repeats chroma differently).
- **Interop** (`crates/image/tests/interop.rs`): ffmpeg must decode our encoders' output to exactly our pixels, or, for JPEG, to pixels close to our decoder's.
- **Mutation test** (`crates/image/tests/robustness.rs`): corrupted fixtures must never panic any decoder, and any image a decoder accepts must round trip through every lossless encoder and encode as JPEG at the same size; any JPEG accepted must optimize losslessly to the same pixels.
- **Self-checks**: every PNG the encoder writes, and every JPEG optimized losslessly, is decoded again and compared with its input before it is returned.
- **cargo-fuzz** (`fuzz/`): the same properties, explored nightly by libFuzzer, plus DEFLATE round trips through an independent decoder.
- **Benchmarks** (`benches/`): size and speed against reference tools, with every output checked for pixel changes.

## Design rules

- **Errors, never panics.** Malformed input is an `Error`. Clippy denies `unwrap`, indexing and unchecked arithmetic in library code.
- **No `unsafe`** anywhere in the workspace.
- **No I/O in the core.** Crates take and return bytes. Files are the CLI's job, and networking is banned (`deny.toml`).
- **Features cut size.** Each codec is optional, so a WASM build that only needs PNG carries only PNG. The npm package ships one module per codec group (`WASM_MODULES` in `xtask`: `basic` for BMP, QOI, Netpbm and TGA, `png` for PNG, `jpeg` for JPEG, `webp` for WebP) and loads each the first time a format needs it, so a page that only handles PNG never downloads the rest. Every module has the same exports; converting between formats of two modules passes raw pixels from one (`decodeRaw`) to the other (`encodeRaw`). The list of formats and what each supports is generated at build time (`wasm/formats.js`), so it needs no module, and detection runs in the module the first bytes point to.
- **One version for everything.** Crates and npm packages are released together (`cargo xtask version`).

## Distribution

- **npm**: `@rupamotion/image` contains the JS API with the WASM modules, plus a launcher for the native CLI, which npm installs from one platform package.
- **crates.io**: `rupamotion-image` for libraries, `rupamotion-image-cli` for `cargo install`.
- **GitHub releases**: CLI archives for every platform, with SHA-256 checksums.

## Key decisions

- **Own encoders, tested decoders.** Encoders, optimizers, quantization and metrics are written in-house, because they decide quality and size, and so that every line ships under MIT: the best-known PNG quantizer, libimagequant, is GPL-licensed. Decoders for complex formats (JPEG, WebP, AVIF, JPEG XL, TIFF) use well-tested, fuzzed, pure-Rust crates: a decoder only reads pixels, and image decoders are where crashes and security bugs concentrate. Simple formats (BMP, QOI, TGA, Netpbm, ICO, GIF) are written in-house, decoders included. Every codec sits behind the `Decoder` / `Encoder` traits, so a dependency can be replaced later without changing callers.
- **One npm package.** `@rupamotion/image` holds the JS API and a CLI launcher. Native binaries live in `@rupamotion/image-<platform>` packages, declared as `optionalDependencies` with `os`, `cpu` and `libc`, so npm installs only the matching one (the pattern esbuild, SWC and oxc use). The list is added at release time by `cargo xtask npm-prepare`. `RUPA_IMAGE_BINARY` overrides the binary path.
- **Minimal dependencies.** Core crates have none. The CLI parses arguments with `lexopt` instead of clap to keep the binary small. A new dependency needs a reason in its pull request and must pass `cargo deny check`. Build tooling (`xtask`) may use convenient crates, since it never ships.
- **JS tooling from oxc.** `oxlint` lints and `oxfmt` formats JavaScript and TypeScript (`pnpm lint`, `pnpm format`). oxfmt is not 1.0 yet, so formatter updates go in their own pull request.
