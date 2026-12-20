---
title: Convert PNG to BMP online for older software
description: Turn PNG images into uncompressed BMP files for older Windows programs and simple tools, with every 8-bit pixel kept. Free and private, in your browser.
h1: PNG to BMP
lead: Turn a PNG into a BMP file that older Windows programs can open.
faq:
  - q: Why is the BMP so much larger than my PNG?
    a: PNG is compressed and BMP is not. The BMP stores every pixel as is, so it is often many times larger. The pixels are the same, only the storage differs.
  - q: Do I lose any quality?
    a: Not for ordinary 8-bit PNG images, which keep every pixel. BMP stores 8 bits per channel, so a 16-bit PNG is reduced to 8 bits.
  - q: Does the BMP keep transparency?
    a: Yes. A PNG with transparent pixels becomes a 32-bit BMP with an alpha channel. Some older programs ignore alpha and show those areas as solid color.
  - q: Will every program open the BMP?
    a: Almost every program reads 24-bit BMP. The converter only uses 32-bit with alpha when the image needs it, and gray images use an 8-bit gray palette.
---

## How it works

1. Drop your PNG files onto the page.
2. Each image is decoded on your device and written as an uncompressed BMP.
3. Download the BMP files and open them in the program that needs them.

## Why convert PNG to BMP

PNG is the better format for almost everything: it is lossless, compressed, and opens everywhere. BMP is worth it only when something asks for it. Older Windows software, simple drawing programs, some games and tools, and code that reads pixels directly may accept BMP but not PNG, because BMP needs no decompression at all.

If that is your case, this converter turns your PNG into a BMP that such programs can read, with the same pixels. If not, keep the PNG, and make it smaller with the [PNG Compressor](/compress-png/) if size is the concern.

## What to expect

The BMP will be much larger than the PNG, often many times larger, because it stores every pixel uncompressed. That is normal and is what makes BMP easy to read.

The converter writes the smallest BMP layout that keeps every pixel: an 8-bit gray palette for gray images, 24-bit color for ordinary images, and 32-bit color with alpha only when some pixel is transparent. A 16-bit PNG is reduced to 8 bits per channel. To go back later, [BMP to PNG](/bmp-to-png/) restores a small PNG with the same pixels.
