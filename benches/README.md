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
| photo (24)     | 15 394 305 |    14 768 329 | 9.2 |      14 636 124 | 31.9 | **14 621 923** | 20.9 | **14 598 573** | 34.3 |
| screenshot (6) |    871 001 |       575 119 | 4.8 |         560 298 | 26.1 |    **547 148** | 15.6 |    **546 181** | 38.2 |
| graphic (4)    |    363 097 |       280 491 | 2.6 |         276 186 | 12.8 |    **271 433** |  7.6 |    **271 181** | 19.4 |
| palette (12)   |  2 538 720 |     2 139 601 | 3.9 |       2 115 975 | 12.4 |  **2 110 059** | 17.7 |  **2 109 707** | 44.4 |

File by file, rupa default is smaller than `oxipng -o 2` on 44 of 46 files and smaller than `oxipng -o max` on 36; rupa `max` is smaller than `oxipng -o max` on 38 and at most 0.63 % larger on the other 8 (six photos, two dithered palettes).

On the synthetic corpus (ffmpeg test sources; `cells` and `life` are random and change between runs):

| Image        |   Input | oxipng `-o 2` |    s | rupa default |    s | oxipng `-o max` |    s |  rupa `max` |        s |
| ------------ | ------: | ------------: | ---: | -----------: | ---: | --------------: | ---: | ----------: | -------: |
| alpha        |  52 022 |        46 541 | 0.36 |   **45 524** | 1.05 |          46 206 | 1.57 |  **45 523** |     2.80 |
| cells        |  33 246 |        28 978 | 0.18 |       29 035 | 0.48 |          28 977 | 0.26 |      29 035 |     0.57 |
| flat-bars    |   4 638 |         3 315 | 0.27 |    **2 769** | 1.66 |           2 768 | 0.81 |   **2 711** |     3.25 |
| fractal-gray | 146 175 |       126 690 | 0.54 |  **126 170** | 2.19 |         126 411 | 2.01 | **126 137** |     5.47 |
| fractal      | 447 408 |       374 983 | 1.32 |  **371 242** | 2.13 |         370 645 | 6.59 |     370 931 | **4.29** |
| gradient     |  71 089 |        70 885 | 0.62 |   **46 858** | 2.00 |          48 467 | 5.26 |  **46 462** | **2.83** |
| life         |  88 879 |        38 958 | 0.32 |       38 960 | 0.38 |          38 958 | 0.28 |      38 960 |     1.05 |
| noise        | 666 240 |        29 094 | 0.21 |   **29 024** | 0.53 |          29 094 | 0.38 |  **29 024** |     1.07 |
| ui-testcard  |  96 218 |        82 484 | 0.44 |   **80 927** | 1.50 |          81 798 | 1.99 |  **80 926** |     3.55 |

(**Bold** here: smaller or faster than the oxipng column it is compared with.) A larger photograph (1920×1080 landscape, 3 552 764 bytes as saved by an editor) was checked by hand: oxipng `-o max` 3 020 416, rupa default 2 996 348, rupa `max` 2 996 331. So was a 256-color PNG of it saved by a popular web service (1 035 002 bytes): oxipng `-o max` 998 876, rupa default 991 625.

### Lossy

On the same photograph, against that web service, which also reduces PNGs to 256 colors (its output: 1 035 002 bytes, PSNR 36.12 dB, 39.12 dB after a 2×2 blur; PSNR with channel weights 0.5, 1, 0.45): `rupa-image optimize --lossy` (quality 80) writes 967 392 bytes (6.5 % smaller) at 36.63 dB and 39.36 dB, without visible banding in the sky. Quality 60 gives 663 925 bytes (128 colors, with some banding).

What is left:

- **Speed**: size has priority, and speed work keeps every output byte-identical. Default takes about 2.3× (photos) to 4.5× (dithered palettes) as long as `oxipng -o 2` and is faster than `oxipng -o max` on photos, screenshots and graphics; `max` on dithered palettes takes about 3.5× as long as `oxipng -o max`, ranking every palette order with every filter strategy by a light near-optimal parse of the whole stream. Most of the remaining time on screenshots is the final near-optimal parse.
- **Size**: a few photos and dithered palettes where oxipng's choices are still up to 0.6 % better.

## JPEG encoding: `jpeg.py`

Compares `rupa-image convert --to jpeg` with libjpeg-turbo (through Pillow, `optimize` and `progressive` on, 4:2:0) and mozjpeg (through sharp, `mozjpeg: true`) on the 24 Kodak photographs of the real corpus:

```sh
pip install pillow                  # libjpeg-turbo
npm install sharp --prefix /tmp/x   # mozjpeg, optional
SHARP=/tmp/x/node_modules/sharp benches/jpeg.py --full
```

Every file is decoded with libjpeg-turbo, which places chroma as JFIF does, and compared with the original by ffmpeg: SSIM and PSNR over R, G and B, and with `--full` VMAF (on luma, trained on what people see) and XPSNR (perceptually weighted, Y:U:V weighted 4:1:1). Each line is the total size of the 24 files and the mean score. The BD-rate is the mean size difference at equal score over the range both encoders cover: negative means rupa's files are smaller for the same quality.

### Results, 2026-12-20

Pillow 13.0 (libjpeg-turbo), sharp 0.35.6 (mozjpeg), ffmpeg 9.0 with libvmaf. The 24 photographs are 15 394 305 bytes as PNG.

| Quality | rupa default                           | mozjpeg                            | libjpeg-turbo                        |
| ------: | -------------------------------------- | ---------------------------------- | ------------------------------------ |
|      50 | **765 952** · SSIM 0.8848 · VMAF 87.32 | 771 475 · SSIM 0.8851 · VMAF 87.44 | 1 020 207 · SSIM 0.9054 · VMAF 91.06 |
|      60 | **889 438** · 0.9005 · 89.10           | 909 442 · 0.9008 · 89.39           | 1 174 845 · 0.9169 · 92.19           |
|      70 | **1 072 257** · 0.9181 · 91.02         | 1 112 657 · 0.9183 · 91.19         | 1 406 820 · 0.9303 · 93.43           |
|      80 | **1 387 457** · 0.9387 · 93.18         | 1 485 461 · 0.9385 · 93.21         | 1 774 627 · 0.9455 · 94.64           |
|      90 | **2 016 916** · 0.9615 · 95.03         | 2 258 634 · 0.9614 · 95.07         | 2 603 444 · 0.9654 · 95.87           |

BD-rates of rupa:

| Against       |        SSIM |        PSNR |       VMAF |       XPSNR |
| ------------- | ----------: | ----------: | ---------: | ----------: |
| mozjpeg       |  **−4.9 %** | **−18.8 %** | **−3.1 %** | **−14.9 %** |
| libjpeg-turbo | **−12.0 %** | **−24.5 %** |     +4.2 % | **−21.2 %** |

rupa's quality numbers are calibrated to mozjpeg's: each gives about the same mean SSIM (the rows above agree to ±0.0003), so the same setting gives a smaller file, 0.7 % at quality 50 and 10.7 % at 90. libjpeg-turbo gives higher quality, and larger files, at the same number. Against mozjpeg rupa wins by all four measures. Against libjpeg-turbo it loses by VMAF, which favors libjpeg-turbo's Annex K tables (mozjpeg loses to them by VMAF too).

How: quantization tables of our own, much flatter than Annex K, tuned on half of these photographs for SSIM and PSNR and checked on the other half (`crates/jpeg/src/tuning.rs`); trellis quantization; Huffman tables per image; and progressive scans, which save 1.3 % (quality 60) to 4.6 % (quality 90) over baseline files. Encoding takes about 140 ms per photograph at the default effort (mozjpeg through sharp: about 80 ms).

What is left: winning at low quality by more than 1–2 %, keeping libjpeg-turbo's VMAF advantage in view, tuning on more than one set of photographs, and lossless optimization of existing JPEGs (new Huffman tables and progressive scans without decoding to pixels).

## Planned

| Measure                                | Compared with                                         |
| -------------------------------------- | ----------------------------------------------------- |
| Encode and decode speed                | sharp (libvips), ImageMagick, Squoosh, mozjpeg, cwebp |
| Output size at equal SSIMULACRA2 score | same                                                  |
| Peak memory                            | same                                                  |
| Install / bundle size                  | same                                                  |
