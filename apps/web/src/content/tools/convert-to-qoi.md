---
title: Convert images to QOI (Quite OK Image Format)
description: Turn PNG, JPEG, BMP, TGA or Netpbm images into lossless QOI files that are very fast to read and write. Free, private, and runs in your browser.
h1: Convert to QOI
lead: Turn any supported image into a QOI file, lossless and very fast to decode.
faq:
  - q: What is a QOI file?
    a: QOI, the Quite OK Image Format, is a simple lossless image format designed to be very fast to encode and decode. Its whole specification fits on a single page.
  - q: Is QOI smaller than PNG?
    a: Usually not. QOI files are typically larger than a well-compressed PNG of the same image. You choose QOI for speed and simplicity, not for size.
  - q: Which images can I convert to QOI?
    a: PNG, JPEG, BMP, TGA and Netpbm files. Each keeps its pixels exactly, apart from 16-bit images, which are reduced to 8 bits per channel since that is what QOI stores.
  - q: Does QOI keep transparency?
    a: Yes. The file is written with an alpha channel when any pixel is transparent, and without one otherwise.
---

## How it works

1. Drop your images onto the page. PNG, JPEG, BMP, TGA and Netpbm all work.
2. Each image is decoded on your device and written as QOI, keeping every pixel.
3. Download the QOI files for your game, app or pipeline.

## What QOI is

QOI, short for Quite OK Image Format, is a young lossless format built around one idea: an image should be quick to read and write with very little code. It compresses with a few simple tricks, such as repeating the previous pixel or storing a small difference from it, instead of the heavier compression PNG uses. A complete reader fits in a few hundred lines, which is why many tools and hobby projects have picked it up.

## When to use it

Choose QOI when decoding speed matters more than file size: textures and sprites a game loads at start, frames a program writes and reads in a loop, or images for software that is easier to build without a PNG library. It is also a good format for testing your own image code, because the format is short and easy to check.

QOI is not a format for the web, since browsers do not open it. For sharing and websites, the [PNG Compressor](/image/compress-png/) gives exact pixels in a smaller file.

## What to expect from each source

BMP and Netpbm files usually get much smaller, since they were not compressed at all, and TGA files often shrink too. A JPEG photo usually grows a lot, because JPEG's lossy compression is far more compact than any lossless format. PNG files usually grow somewhat; [PNG to QOI](/image/png-to-qoi/) explains why. Either way the file is RGB, or RGBA when some pixel is transparent, and every 8-bit pixel is kept exactly. A QOI file you drop comes back unchanged unless writing it again makes it smaller.
