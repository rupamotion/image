# Benchmarks

Public, reproducible benchmarks back the "tiny and fast" claim. Each corpus is built by a script, every output is checked for pixel changes, and results print as a table.

## PNG optimization: `png.sh`

Compares `rupa-image optimize` with [oxipng](https://github.com/shssoichiro/oxipng), the reference lossless PNG optimizer, on two corpora:

```sh
cargo build --release -p rupamotion-image-cli
benches/corpus.sh         # real content into tests/corpus (needs curl, ffmpeg, Chrome)
benches/png.sh --real     # on that corpus; needs ffmpeg and oxipng on PATH
benches/png.sh            # on a synthetic corpus generated with ffmpeg
```

Both tools strip metadata (`oxipng --strip safe`). Every output is decoded and compared with the input pixels; none differ.

The real corpus (`benches/corpus.sh`, kept out of git) has four kinds of content:

- **photo**: the 24 photographs of the Kodak Lossless True Color Image Suite (768×512), released by Kodak for unrestricted use, downloaded once and checked against `benches/kodak.sha256`.
- **screenshot**: a dashboard, an article and a code editor (`benches/pages`) rendered by headless Chrome at 1× and 2×: antialiased text, flat UI, shadows and gradients.
- **graphic**: an app icon and an illustration on a transparent background, at two sizes each.
- **palette**: 256-color dithered versions of photos, a screenshot and the illustration, as quantizing tools such as pngquant save them, made with ffmpeg's `palettegen` and `paletteuse` (not with our own quantizer).

### Results, 2026-12-19

oxipng 10.2.1, rupa-image 0.0.0, Windows 11, 8 threads (4 cores). Sizes in bytes, summed per kind; times in seconds, summed, one run, wall clock on all cores including process start-up. **Bold**: smaller than `oxipng -o max`.

| Kind (files)   |      Input | oxipng `-o 2` |   s | oxipng `-o max` |    s |   rupa default |    s |     rupa `max` |    s |
| -------------- | ---------: | ------------: | --: | --------------: | ---: | -------------: | ---: | -------------: | ---: |
| photo (24)     | 15 394 305 |    14 768 329 | 7.6 |      14 636 124 | 24.7 | **14 621 923** | 32.3 | **14 598 573** | 48.3 |
| screenshot (6) |    871 001 |       575 119 | 4.0 |         560 298 | 19.5 |    **547 148** | 13.9 |    **546 181** | 33.7 |
| graphic (4)    |    363 097 |       280 491 | 2.0 |         276 186 | 10.1 |    **271 433** |  6.4 |    **271 181** | 15.2 |
| palette (12)   |  2 538 720 |     2 139 601 | 3.2 |       2 115 975 |  9.1 |  **2 110 059** | 25.4 |  **2 109 707** | 93.7 |

File by file, rupa default is smaller than `oxipng -o 2` on 44 of 46 files and smaller than `oxipng -o max` on 36; rupa `max` is smaller than `oxipng -o max` on 38 and at most 0.63 % larger on the other 8 (six photos, two dithered palettes).

On the synthetic corpus (ffmpeg test sources; `cells` and `life` are random and change between runs):

| Image        |   Input | oxipng `-o 2` |    s | rupa default |    s | oxipng `-o max` |    s |  rupa `max` |        s |
| ------------ | ------: | ------------: | ---: | -----------: | ---: | --------------: | ---: | ----------: | -------: |
| alpha        |  52 022 |        46 541 | 0.32 |   **45 524** | 1.06 |          46 206 | 1.37 |  **45 523** |     2.56 |
| cells        |  29 187 |        25 205 | 0.17 |       25 396 | 0.54 |          25 416 | 0.24 |  **25 379** |     0.84 |
| flat-bars    |   4 638 |         3 315 | 0.24 |    **2 769** | 1.65 |           2 768 | 0.78 |   **2 711** |     3.01 |
| fractal-gray | 146 175 |       126 690 | 0.50 |  **126 170** | 2.14 |         126 411 | 1.71 | **126 137** |     5.41 |
| fractal      | 447 408 |       374 983 | 0.99 |  **371 242** | 2.22 |         370 645 | 4.47 |     370 931 | **4.06** |
| gradient     |  71 089 |        70 885 | 0.57 |   **46 858** | 1.60 |          48 467 | 4.62 |  **46 462** | **1.99** |
| life         |  88 825 |        38 958 | 0.21 |       38 972 | 0.37 |          38 958 | 0.23 |      38 964 |     0.88 |
| noise        | 666 240 |        29 094 | 0.18 |   **29 024** | 0.72 |          29 094 | 0.31 |  **29 024** |     1.40 |
| ui-testcard  |  96 218 |        82 484 | 0.37 |   **80 927** | 1.18 |          81 798 | 1.61 |  **80 926** |     3.19 |

(**Bold** here: smaller or faster than the oxipng column it is compared with.) A larger photograph (1920×1080 landscape, 3 552 764 bytes as saved by an editor) was checked by hand: oxipng `-o max` 3 020 416, rupa default 2 996 348, rupa `max` 2 996 331. So was a 256-color PNG of it saved by a popular web service (1 035 002 bytes): oxipng `-o max` 998 876, rupa default 991 625.

### Lossy

On the same photograph, against that web service, which also reduces PNGs to 256 colors (its output: 1 035 002 bytes, PSNR 36.12 dB, 39.12 dB after a 2×2 blur; PSNR with channel weights 0.5, 1, 0.45): `rupa-image optimize --lossy` (quality 80) writes 967 392 bytes (6.5 % smaller) at 36.63 dB and 39.36 dB, without visible banding in the sky. Quality 60 gives 663 925 bytes (128 colors, with some banding).

What is left:

- **Speed**: size has priority. Default takes about 2–8× as long as `oxipng -o 2` and is still faster than `oxipng -o max` on screenshots and graphics; `max` on dithered palettes takes about 10× as long as `oxipng -o max`, ranking every palette order with every filter strategy by a light near-optimal parse of the whole stream.
- **Size**: a few photos and dithered palettes where oxipng's choices are still up to 0.6 % better.

## Planned

| Measure                                | Compared with                                         |
| -------------------------------------- | ----------------------------------------------------- |
| Encode and decode speed                | sharp (libvips), ImageMagick, Squoosh, mozjpeg, cwebp |
| Output size at equal SSIMULACRA2 score | same                                                  |
| Peak memory                            | same                                                  |
| Install / bundle size                  | same                                                  |
