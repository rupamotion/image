---
title: Convert PNG to BMP online for older software
description: Turn PNG images into uncompressed BMP files for older Windows programs and simple tools, with every 8-bit pixel kept. Free and private, in your browser.
h1: PNG to BMP
lead: Turn a PNG into a BMP file that older Windows programs can open.
faq:
  - q: What do I give up by leaving PNG?
    a: Compression, mostly. The BMP holds the same pixels but is often many times larger. A 16-bit PNG is reduced to 8 bits per channel, and a color profile, gamma or text stored in the PNG is not carried over.
  - q: Why did my small palette PNG turn into a large BMP?
    a: A PNG can store up to 256 colors as a palette with one byte or less per pixel. This converter writes palettes only for gray images, so a color palette PNG becomes 24-bit color, three bytes per pixel.
  - q: Does the BMP keep the transparent background?
    a: Yes. A PNG with transparent pixels becomes a 32-bit BMP with an alpha channel. Some older programs ignore alpha and show those areas as solid color, so check the result in the program you need it for.
  - q: Can I get my PNG back later?
    a: Yes. Converting the BMP back with BMP to PNG gives the same 8-bit pixels in a small PNG again.
---

## How it works

1. Drop your PNG files onto the page.
2. Each PNG is unpacked on your device and its pixels are stored as a plain bitmap.
3. Download the BMP files and load them into the program that refused your PNG.

## What you lose and gain by leaving PNG

PNG is compressed, lossless, supports transparency and opens everywhere. For almost every purpose it is the better file. Leaving it costs you size above all: the BMP stores every pixel as is, so it is usually many times larger. A palette PNG, such as a [lossy PNG](/image/lossy-png/) or a small icon, grows the most, because its palette becomes full 24-bit color. Extras that PNG can carry, such as a color profile, gamma or text, do not come along.

What you gain is simplicity. A BMP needs no decompression at all, so a program can read it with very little code. That is why older Windows software, simple drawing programs and some games and tools accept BMP but not PNG.

## When it is worth it

Convert PNG to BMP only when something asks for it, for example a legacy program that refuses your PNG. If you just want a smaller or different file, keep the PNG and use the [PNG Compressor](/image/compress-png/) instead.

For the BMP layouts this converter writes, and how other formats turn into BMP, see [Convert to BMP](/image/convert-to-bmp/). To go back later, [BMP to PNG](/image/bmp-to-png/) restores a small PNG with the same pixels.
