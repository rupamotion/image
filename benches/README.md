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

| Image        |   Input | oxipng `-o 2` |    s | rupa default |        s | oxipng `-o max` |    s |  rupa `max` |        s |
| ------------ | ------: | ------------: | ---: | -----------: | -------: | --------------: | ---: | ----------: | -------: |
| alpha        |  52 022 |        46 541 | 0.29 |   **45 923** |     0.58 |          46 206 | 1.28 |  **45 925** | **0.74** |
| cells        |  32 784 |        28 774 | 0.14 |   **28 682** |     0.23 |          28 816 | 0.23 |  **28 682** |     0.32 |
| flat-bars    |   4 638 |         3 315 | 0.22 |    **2 723** |     0.54 |           2 768 | 0.71 |   **2 711** |     1.09 |
| fractal-gray | 146 175 |       126 690 | 0.45 |  **126 173** |     0.63 |         126 411 | 1.49 | **126 134** |     1.84 |
| fractal      | 447 408 |       374 983 | 0.97 |  **374 079** | **0.81** |         370 645 | 3.67 |     370 897 | **1.59** |
| gradient     |  71 089 |        70 885 | 0.56 |   **46 820** |     0.99 |          48 467 | 4.46 |  **46 426** | **1.33** |
| life         |  88 906 |        38 968 | 0.13 |       38 973 |     0.20 |          38 962 | 0.18 |  **38 959** |     0.45 |
| noise        | 666 240 |        29 094 | 0.15 |   **29 024** |     0.32 |          29 094 | 0.27 |  **29 024** |     0.44 |
| ui-testcard  |  96 218 |        82 484 | 0.33 |   **81 181** |     0.67 |          81 798 | 1.32 |  **81 179** | **0.86** |

Where we stand (size has priority over speed):

- **Default against `oxipng -o 2`**: smaller on 8 of 9 images (5 bytes larger on the random `life`), by up to 34 % on `gradient` and 18 % on `flat-bars`. Default is even smaller than `oxipng -o max` on 6 images. It is 1.3–2× slower than `-o 2`, and faster on `fractal`.
- **`max` against `oxipng -o max`**: smaller on 8 of 9 images; 0.07 % larger on `fractal`. Faster on 4 (up to 3.4× on `gradient`), slower on the small low-bit-depth images, `flat-bars` and `fractal-gray`.

What changed in the latest rounds: deeper match search (256 tree nodes) and up to five cost-model passes at both efforts; estimates scale only the coded data and count one block header, so very compressible images rank correctly; layouts whose estimates tie within 1 % all get the final compression; the five filter types of a layout are computed on separate cores.

What closes the remaining gaps:

- **Speed at default effort**: default ranks nine filter strategies with a sampled near-optimal parse, where `oxipng -o 2` ranks four with fast lazy matching; that ranking is what finds the 34 % on `gradient`. Cheaper rankings tried so far all picked the wrong filter on `gradient` or `fractal-gray`. The match finder is not memory-bound on this machine (16-bit tables that fit in L2 made no difference); its cost is the tree walk's unpredictable branches.
- **Size**: `fractal` at `max`, where libdeflate's level 12 still wins by 0.07 %.
- **Evidence**: a corpus of real photos, screenshots and graphics instead of synthetic sources.

## Planned

| Measure                                | Compared with                                         |
| -------------------------------------- | ----------------------------------------------------- |
| Encode and decode speed                | sharp (libvips), ImageMagick, Squoosh, mozjpeg, cwebp |
| Output size at equal SSIMULACRA2 score | same                                                  |
| Peak memory                            | same                                                  |
| Install / bundle size                  | same                                                  |
