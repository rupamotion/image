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
|      50 | **754 578** · SSIM 0.8848 · VMAF 87.32 | 771 475 · SSIM 0.8851 · VMAF 87.44 | 1 020 207 · SSIM 0.9054 · VMAF 91.06 |
|      60 | **876 633** · 0.9005 · 89.10           | 909 442 · 0.9008 · 89.39           | 1 174 845 · 0.9169 · 92.19           |
|      70 | **1 058 311** · 0.9181 · 91.02         | 1 112 657 · 0.9183 · 91.19         | 1 406 820 · 0.9303 · 93.43           |
|      80 | **1 371 997** · 0.9387 · 93.18         | 1 485 461 · 0.9385 · 93.21         | 1 774 627 · 0.9455 · 94.64           |
|      90 | **2 000 811** · 0.9615 · 95.03         | 2 258 634 · 0.9614 · 95.07         | 2 603 444 · 0.9654 · 95.87           |

BD-rates of rupa:

| Against       |        SSIM |        PSNR |       VMAF |       XPSNR |
| ------------- | ----------: | ----------: | ---------: | ----------: |
| mozjpeg       |  **−6.1 %** | **−19.8 %** | **−4.3 %** | **−15.9 %** |
| libjpeg-turbo | **−13.0 %** | **−25.4 %** |     +3.1 % | **−22.1 %** |

rupa's quality numbers are calibrated to mozjpeg's: each gives about the same mean SSIM (the rows above agree to ±0.0003), so the same setting gives a smaller file, 2.2 % at quality 50 and 11.4 % at 90. libjpeg-turbo gives higher quality, and larger files, at the same number. Against mozjpeg rupa wins by all four measures. Against libjpeg-turbo it loses by VMAF, which favors libjpeg-turbo's Annex K tables (mozjpeg loses to them by VMAF too).

How: quantization tables of our own, much flatter than Annex K, tuned on half of these photographs for SSIM and PSNR and checked on the other half (`crates/jpeg/src/tuning.rs`); trellis quantization; Huffman tables per image; and progressive scans: the IJG script, spectral selection, and a script searched for each image, whichever is smallest. Encoding takes about 200 ms per photograph at the default effort (mozjpeg through sharp: about 80 ms).

What is left: winning at low quality by more than 1–2 %, keeping libjpeg-turbo's VMAF advantage in view, and tuning on more than one set of photographs.

### Lossless JPEG

`rupa-image optimize` without a quality on JPEG files from other encoders, the first six Kodak photographs each, every result checked to decode to the original's pixels (none differed):

| Source                                                     | Files | Before (bytes) | After (bytes) |     Change |
| ---------------------------------------------------------- | ----: | -------------: | ------------: | ---------: |
| libjpeg-turbo baseline, standard tables (q85)              |     6 |        574 509 |       543 658 | **−5.4 %** |
| … 4:4:4 (q90)                                              |     6 |        858 600 |       812 466 | **−5.4 %** |
| … 4:2:2 (q75)                                              |     6 |        451 156 |       430 233 | **−4.6 %** |
| … gray (q80)                                               |     6 |        443 048 |       420 973 | **−5.0 %** |
| … CMYK (q80)                                               |     6 |      1 361 481 |     1 276 393 | **−6.2 %** |
| … with restart markers (q80)                               |     6 |        492 441 |       462 248 | **−6.1 %** |
| libjpeg-turbo progressive, optimized (q85)                 |     6 |        547 830 |       543 658 | **−0.8 %** |
| … with restart markers (q80)                               |     6 |        474 622 |       462 248 | **−2.6 %** |
| … odd sizes (q70)                                          |     6 |        365 414 |       359 703 | **−1.6 %** |
| libjpeg-turbo through Pillow, optimize + progressive (q80) |     6 |        467 295 |       462 248 | **−1.1 %** |
| mozjpeg through sharp (q50)                                |     6 |        203 678 |       201 441 | **−1.1 %** |
| mozjpeg through sharp (q80)                                |     6 |        393 857 |       391 864 | **−0.5 %** |
| mozjpeg through sharp (q95)                                |     6 |        839 269 |       836 890 | **−0.3 %** |
| ffmpeg (`-q:v 3`)                                          |     3 |        278 964 |       271 241 | **−2.8 %** |

Baseline files gain most from Huffman tables made for them and progressive scans; files libjpeg already optimized gain from the scan script searched for each image, which beats even mozjpeg's own scan optimization. Restart markers are not written again. About 100 ms per photograph. The harness is an ignored test: `LOSSLESS_DIR=<dir of .jpg> cargo test --release -p rupamotion-image-jpeg lossless -- --ignored --nocapture`.

## WebP encoding: `webp.py`

Compares `rupa-image` with libwebp, the library behind cwebp, through ffmpeg (which passes RGBA to libwebp, so libwebp converts to YUV itself):

```sh
cargo build --release -p rupamotion-image-cli
benches/corpus.sh            # the real corpus, as for png.sh
benches/webp.py              # lossless on every kind, then lossy on the photographs
benches/webp.py --lossless   # or one half only
```

Every lossless file is decoded by ffmpeg and must give back the source pixels; libwebp's may differ only in the color of fully transparent pixels, which it changes by default (rupa-image keeps them, as `cwebp -exact` would). Lossy files are decoded by rupa-image, which upsamples chroma as libwebp and browsers do, and scored against the source with ffmpeg (SSIM and PSNR over R, G and B, as for JPEG).

### Results, 2026-12-21

ffmpeg 9.0.2 with libwebp, rupa-image 0.0.0, Windows 11, 8 threads (4 cores). Sizes in bytes, summed per kind; times in seconds, summed, wall clock including process start-up (libwebp's include ffmpeg's).

Lossless, against libwebp at its slowest, smallest setting (`-m 6 -q 100`, as `cwebp -lossless -m 6 -q 100`):

| Kind (files)   |  PNG input |  rupa default |    s |     rupa `max` |   s | libwebp `-m 6` |     s |
| -------------- | ---------: | ------------: | ---: | -------------: | --: | -------------: | ----: |
| photo (24)     | 15 394 305 |    11 251 410 | 46.5 | **11 185 088** |  69 |     11 204 040 | 204.3 |
| screenshot (6) |    871 001 |   **304 958** | 23.1 |    **302 174** |  36 |        308 636 |  21.4 |
| graphic (4)    |    363 097 |       181 486 |  9.2 |        179 706 |  14 |        179 644 |   9.9 |
| palette (12)   |  2 538 720 | **1 925 520** | 26.7 |  **1 919 752** |  49 |      1 932 160 | 110.5 |

(**Bold**: smaller than libwebp.) At default effort, rupa-image is smaller than libwebp's smallest files on screenshots (1.2 %) and dithered palettes (0.3 %), within 0.4 % on photographs in under a quarter of the time, and 1.0 % larger on graphics with transparency; at `max` it is smaller on photographs too, and level on graphics. Against the PNG files of the corpus, lossless WebP is 27 % smaller on photographs, 65 % on screenshots, 50 % on graphics and 24 % on dithered palettes.

Lossy, on the 24 photographs at qualities 50 to 90, against libwebp at method 4 (cwebp's default) and 6 (its slowest):

| Quality | rupa bytes |   SSIM |   PSNR | `-m 4` bytes |   SSIM |   PSNR | `-m 6` bytes |   SSIM |   PSNR |
| ------: | ---------: | -----: | -----: | -----------: | -----: | -----: | -----------: | -----: | -----: |
|      50 |    808 836 | 0.9125 | 33.173 |      851 490 | 0.9133 | 33.238 |      793 590 | 0.9081 | 33.009 |
|      60 |    919 368 | 0.9230 | 33.898 |      971 646 | 0.9241 | 33.972 |      906 748 | 0.9196 | 33.732 |
|      70 |  1 053 108 | 0.9330 | 34.728 |    1 102 134 | 0.9334 | 34.693 |    1 034 864 | 0.9299 | 34.481 |
|      80 |  1 411 332 | 0.9513 | 36.571 |    1 434 822 | 0.9504 | 36.369 |    1 361 680 | 0.9479 | 36.184 |
|      90 |  2 253 578 | 0.9721 | 39.630 |    2 371 408 | 0.9728 | 39.556 |    2 276 590 | 0.9716 | 39.447 |

BD-rates (rupa's mean size difference at equal score; negative: rupa is smaller): against `-m 4`, **−3.68 %** at equal SSIM and **−4.98 %** at equal PSNR; against `-m 6`, **−2.77 %** at equal SSIM and **−2.56 %** at equal PSNR. Part of the PSNR gain is sharp YUV, which rupa-image uses on photographs by default and libwebp only when asked (`-sharp_yuv`, which ffmpeg does not pass). At the same quality number, rupa's SSIM is within 0.001 of libwebp's (`-m 4`), so quality numbers carry over from cwebp.

What is left:

- **Lossless graphics with transparency**: 1 % larger than libwebp at default effort, mostly on icons. libwebp by default rewrites the color of fully transparent pixels to whatever predicts best; rupa-image keeps them, as `cwebp -exact` does.
- **Lossy on screenshots**: sharp YUV gains PSNR there but loses SSIM, so it stays off for images with many flat blocks; a trellis search for coefficient levels improved PSNR per byte but lost on SSIM, so it is not used.

## Planned

| Measure                                | Compared with                                         |
| -------------------------------------- | ----------------------------------------------------- |
| Encode and decode speed                | sharp (libvips), ImageMagick, Squoosh, mozjpeg, cwebp |
| Output size at equal SSIMULACRA2 score | same                                                  |
| Peak memory                            | same                                                  |
| Install / bundle size                  | same                                                  |
