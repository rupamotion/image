---
name: Formats and quality
title: Formats and quality | Rupamotion Image
description: Which image formats Rupamotion Image reads and writes, how lossless and lossy modes differ, and how to choose quality and effort.
h1: Formats and quality
lead: What each format can do here, and how to choose settings.
order: 5
---

## Supported formats

| Format | Name in options | Read | Write | Optimize |
| ------ | --------------- | ---- | ----- | -------- |
| PNG    | `png`           | Yes  | Yes   | Yes      |
| JPEG   | `jpeg`          | Yes  | Yes   | Yes      |
| WebP   | `webp`          | Yes  | Yes   | Yes      |
| BMP    | `bmp`           | Yes  | Yes   | No       |
| QOI    | `qoi`           | Yes  | Yes   | No       |
| Netpbm | `pnm`           | Yes  | Yes   | No       |
| TGA    | `tga`           | Yes  | Yes   | No       |

GIF, ICO, TIFF, AVIF, HEIF and JPEG XL files are recognized, but not read or written. Animated PNG and WebP files are refused rather than reduced to one frame.

## Which format to choose

- **Photos on a website**: lossy WebP, or JPEG where WebP is not accepted.
- **Screenshots, logos and diagrams**: lossless WebP or PNG.
- **Images you will edit again**: PNG, which keeps every pixel and opens everywhere.
- **BMP, QOI, Netpbm and TGA**: only when a program asks for them. Their files are usually much larger.

## Lossless and lossy

| Format | Without a quality                                        | With a quality                                    |
| ------ | -------------------------------------------------------- | ------------------------------------------------- |
| PNG    | Every pixel kept                                         | At most 256 colors, with dithering                |
| JPEG   | Optimizing keeps every pixel; converting uses quality 80 | Encoded again at that quality                     |
| WebP   | Every pixel kept                                         | Encoded at that quality; transparency stays exact |

A PNG that cannot reach the quality with 256 colors stays lossless, so a lossy PNG never looks worse than you asked for.

JPEG has no transparency. Transparent areas become white.

## Quality

Quality goes from 0 to 100, and 80 is a good place to start. Go lower for thumbnails and higher for images people will look at closely.

The numbers do not mean the same in every format. For JPEG they give about the quality mozjpeg gives at the same number, and for WebP about what cwebp gives.

Each lossy save loses a little more, so keep your original and always compress from it.

## Effort

Effort changes how long the search for a small file takes.

| Effort    | Use it for                                  |
| --------- | ------------------------------------------- |
| `fast`    | Large batches, or while a user waits        |
| `default` | Almost everything                           |
| `max`     | Files you publish once and serve many times |

In lossless mode, effort never changes the pixels.

## Metadata

Optimizing removes text, time and Exif data, which can include where a photo was taken. What changes how the image looks stays: the color profile, and the orientation of photos taken with the camera turned.

Some phones store more after the image in a JPEG file, such as the video of a Motion Photo or the gain map of an HDR photo. That is removed too.

One exception: a damaged JPEG that cannot be cleaned without changing its pixels is returned as it is, metadata included.

To keep all of it, use `--keep-metadata` on the command line or `keepMetadata: true` in JavaScript.

Converting keeps only the color profile, and only between PNG, JPEG and WebP. BMP, QOI, Netpbm and TGA cannot store one, so colors can look different if the image did not use sRGB. A JPEG photo taken with the camera turned is stored upright.
