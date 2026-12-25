---
name: Command line
title: Command line guide | Rupamotion Image
description: Every rupa-image command and option, with examples for optimizing, converting, batch work, JSON output and exit codes.
h1: Command line
lead: The rupa-image program optimizes, converts and inspects image files.
order: 2
---

[Install it first](/image/docs/#install-the-command-line-tool), then run `rupa-image --help` for a summary at any time.

## Optimize

`optimize` makes PNG, JPEG and WebP files smaller and keeps their format. Without `--lossy` or `--quality`, no pixel changes.

Say where the result goes with one of these three:

```sh
rupa-image optimize photo.png --in-place           # replace the file
rupa-image optimize photo.png -d small             # write small/photo.png
rupa-image optimize photo.png -o photo.min.png     # write one named file
```

For much smaller files, choose lossy compression:

```sh
rupa-image optimize photo.png --lossy -d small     # quality 80
rupa-image optimize photo.jpg -q 75 -d small       # any quality from 0 to 100
```

The result is never larger than the input. If a file cannot be made smaller, you get the same bytes back.

`--in-place` writes a new file and then swaps it in, so a failure never leaves a damaged image. Permissions are kept, and a symbolic link still points to its file. Read-only files are refused. If the file has other hard links, those keep the old version.

## Convert

`convert` writes a file in another format, next to the original unless you say otherwise.

```sh
rupa-image convert logo.png --to webp              # logo.webp, lossless
rupa-image convert photo.jpg --to webp -q 80       # photo.webp, lossy
rupa-image convert scan.bmp -o scan.png            # format from the file name
```

The color profile is kept between PNG, JPEG and WebP. BMP, QOI, Netpbm and TGA cannot store one, so it is dropped. Other metadata is not copied.

The format is detected from the contents of the file. TGA files have no signature, so they are recognized by the `.tga` extension. If a TGA file has another extension, name the format:

```sh
rupa-image convert texture.bin --from tga --to png
```

## Many files

Both commands take any number of files:

```sh
rupa-image optimize *.png *.jpg -d small
rupa-image convert *.bmp --to png -d converted
```

PowerShell does not expand `*.png` for programs. Pass the files like this instead:

```powershell
rupa-image optimize (Get-ChildItem *.png) -d small
```

If one file fails, the others are still processed. When two files would get the same output name, such as `a.bmp` and `a.tga` with `--to png`, neither is written: convert them into different directories.

Directories are not searched for images, and there is no reading from standard input or writing to standard output. Pass the files by name.

## Inspect

```sh
rupa-image info photo.png      # format and size of a file
rupa-image formats             # formats this version reads and writes
```

## Options

| Option                   | Works with | What it does                                                    |
| ------------------------ | ---------- | --------------------------------------------------------------- |
| `-o`, `--output <file>`  | both       | Output file, for a single input                                 |
| `-d`, `--out-dir <dir>`  | both       | Output directory, created if missing                            |
| `--lossy`                | both       | Lossy compression at quality 80, for PNG, JPEG and WebP         |
| `-q`, `--quality <n>`    | both       | Lossy compression at a quality from 0 to 100                    |
| `-e`, `--effort <level>` | both       | `fast`, `default` or `max`: how hard to search for a small file |
| `--force`                | both       | Overwrite output files that exist                               |
| `--max-pixels <n>`       | both       | Refuse larger images; 268 435 456 pixels when not given         |
| `--in-place`             | `optimize` | Replace each input file                                         |
| `--keep-metadata`        | `optimize` | Keep [metadata](/image/docs/formats/#metadata)                  |
| `-t`, `--to <format>`    | `convert`  | Output format                                                   |
| `-f`, `--from <format>`  | `convert`  | Input format, when it cannot be detected                        |
| `--json`                 | all        | Print JSON instead of text                                      |

## Use it in scripts

With `--json`, `optimize` and `convert` print one entry per file:

```sh
rupa-image optimize photo.png missing.png -d small --json
```

```json
[
  {
    "input": "photo.png",
    "output": "small/photo.png",
    "from": "png",
    "to": "png",
    "width": 1200,
    "height": 630,
    "inputBytes": 48210,
    "outputBytes": 32772,
    "unchanged": false
  },
  { "input": "missing.png", "error": "No such file or directory (os error 2)" }
]
```

The output is one line; it is spread out here to be easier to read. `unchanged` is `true` when `--in-place` left a file alone because it was already as small as it gets.

| Exit code | Meaning                                   |
| --------- | ----------------------------------------- |
| `0`       | Every file succeeded                      |
| `1`       | At least one file failed                  |
| `2`       | The command or its options were not valid |
| `127`     | npm only: the native program is missing   |

## Common messages

- **`photo.webp exists; use --force to overwrite it`**: an output file is already there. Add `--force` or choose another directory with `-d`.
- **`small/a.png would also be written from b/a.png`**: two of the files get the same output name. Process them separately, into different directories.
- **`output would overwrite the input; use --in-place to replace it`**: the result has the same name as the original. Add `--in-place` to `optimize`, or write to another directory.
