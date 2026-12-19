# Benchmarks

Public, reproducible benchmarks back the "tiny and fast" claim. Each script generates its own corpus, checks every output for pixel changes, and prints a table.

## PNG optimization: `png.sh`

Compares `rupa-image optimize` with [oxipng](https://github.com/shssoichiro/oxipng), the reference lossless PNG optimizer.

```sh
cargo build --release -p rupamotion-image-cli
benches/png.sh            # needs ffmpeg and oxipng on PATH
```

Both tools strip metadata (`oxipng --strip safe`). Every output is decoded and compared with the input pixels; none differ.

### Results, 2026-12-19

oxipng 10.2.1, rupa-image 0.0.0, Windows 11, 8 threads (4 cores). Sizes in bytes; times in seconds, best of three runs, wall clock on all cores, including about 0.06 s of process start-up that both tools pay. The corpus is synthetic (ffmpeg test sources), so treat it as a first signal, not a verdict; `cells` and `life` are random and change between runs. **Bold**: smaller or faster than the oxipng column it is compared with.

| Image        |   Input | oxipng `-o 2` |    s | rupa default |    s | oxipng `-o max` |    s |  rupa `max` |        s |
| ------------ | ------: | ------------: | ---: | -----------: | ---: | --------------: | ---: | ----------: | -------: |
| alpha        |  52 022 |        46 541 | 0.27 |   **45 628** | 0.70 |          46 206 | 1.11 |  **45 605** | **1.01** |
| cells        |  29 538 |        25 642 | 0.14 |       25 648 | 0.39 |          25 697 | 0.20 |  **25 648** |     0.56 |
| flat-bars    |   4 638 |         3 315 | 0.21 |    **2 765** | 0.85 |           2 768 | 0.67 |   **2 711** |     1.50 |
| fractal-gray | 146 175 |       126 690 | 0.45 |  **126 170** | 1.13 |         126 411 | 1.56 | **126 137** |     2.89 |
| fractal      | 447 408 |       374 983 | 0.95 |  **374 081** | 1.21 |         370 645 | 4.23 |     370 931 | **1.77** |
| gradient     |  71 089 |        70 885 | 0.53 |   **46 858** | 1.33 |          48 467 | 4.66 |  **46 462** | **1.67** |
| life         |  88 910 |        38 966 | 0.13 |       38 968 | 0.26 |          38 963 | 0.18 |      38 968 |     0.73 |
| noise        | 666 240 |        29 094 | 0.14 |   **29 024** | 0.49 |          29 094 | 0.25 |  **29 024** |     0.83 |
| ui-testcard  |  96 218 |        82 484 | 0.32 |   **80 927** | 0.90 |          81 798 | 1.49 |  **80 926** | **1.30** |

A real photograph (1920×1080 landscape, 3 552 764 bytes as saved by an editor) is not in the corpus but was checked by hand: oxipng `-o max` 3 020 416, rupa default 3 015 915, rupa `max` 2 996 651.

Where we stand (size has priority over speed):

- **Default against `oxipng -o 2`**: smaller on 7 of 9 images and on the photograph, by up to 34 % on `gradient` and 17 % on `flat-bars`; a few bytes larger on the random `cells` and `life`. It is smaller than `oxipng -o max` on 6 images. It takes 1.3–4× as long as `-o 2`.
- **`max` against `oxipng -o max`**: smaller on 7 of 9 images and on the photograph; 0.08 % larger on `fractal`, a few bytes on `life`. Faster on 4 (up to 2.8× on `gradient`).

### Lossy

On the same photograph, against a popular web service that also reduces PNGs to 256 colors (its output: 1 035 002 bytes, PSNR 36.12 dB, 39.12 dB after a 2×2 blur; PSNR with channel weights 0.5, 1, 0.45): `rupa-image optimize --lossy` (quality 80) writes 967 392 bytes (6.5 % smaller) at 36.63 dB and 39.36 dB, without visible banding in the sky. Quality 60 gives 663 925 bytes (128 colors, with some banding).

What closes the remaining gaps:

- **Speed**: default ranks nine filter strategies with a sampled near-optimal parse (from two starting models), where `oxipng -o 2` ranks four with fast lazy matching; that ranking is what finds the 34 % on `gradient`. Cheaper rankings tried so far all picked the wrong filter somewhere.
- **Size**: per-row filter choice on dithered palettes, where oxipng's brute-force strategy still finds better rows (on the web service's file, oxipng reaches 998 876 bytes and we 1 031 836); `fractal` at `max`.
- **Evidence**: a corpus of real photos, screenshots and graphics instead of synthetic sources.

## Planned

| Measure                                | Compared with                                         |
| -------------------------------------- | ----------------------------------------------------- |
| Encode and decode speed                | sharp (libvips), ImageMagick, Squoosh, mozjpeg, cwebp |
| Output size at equal SSIMULACRA2 score | same                                                  |
| Peak memory                            | same                                                  |
| Install / bundle size                  | same                                                  |
