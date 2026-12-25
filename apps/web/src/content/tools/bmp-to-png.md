---
title: Convert BMP to PNG online and shrink the file
description: Turn large BMP files into PNG with exactly the same pixels, usually at a fraction of the size. Free, private, and runs entirely in your browser.
h1: BMP to PNG
lead: Turn a large BMP into a much smaller PNG with exactly the same pixels.
faq:
  - q: Will I lose quality converting BMP to PNG?
    a: No. PNG is lossless, so every pixel of your BMP is kept exactly. Each PNG is decoded and checked against the image before you get it.
  - q: How much smaller will the PNG be?
    a: It depends on the image. BMP is usually stored without compression, so screenshots, diagrams and graphics often shrink to a small fraction of the size, while photos shrink less.
  - q: Which BMP files can it read?
    a: Palette images with 1, 2, 4 or 8 bits, 16, 24 and 32-bit color, bit fields, and RLE compressed files, with the usual Windows and OS/2 headers. BMP files that embed JPEG or PNG data are not supported.
  - q: Does it keep transparency?
    a: Yes. If your 32-bit BMP has an alpha channel, the PNG keeps it. An alpha channel that is zero everywhere is treated as no transparency, since many programs write it that way by mistake.
---

## How it works

1. Drop your BMP files onto the page.
2. Each bitmap is decoded on your device and saved as a PNG, compressed as small as PNG allows.
3. Download the PNG files and compare their size with the originals.

## Why BMP files are so large

BMP, the classic Windows bitmap, normally stores every pixel without compression. A full HD screenshot takes about 6 MB as a 24-bit BMP no matter what is on it. That makes BMP simple for any program to read, but wasteful to keep, send or put on a website.

PNG stores exactly the same pixels, with lossless compression. Large areas of one color, repeated patterns and text compress very well, so screenshots and graphics often become many times smaller. Photos compress less, but still well below the size of a BMP.

## What you get

Your bitmap is compressed by the same optimizer as the [PNG Compressor](/image/compress-png/), and the PNG is checked against it pixel for pixel.

Old bitmaps benefit in particular ways. A BMP with 256 colors or fewer can become a palette PNG at 1, 2, 4 or 8 bits per pixel, so a 16-color bitmap stays tiny. RLE compressed bitmaps are unpacked and compressed far better. In 16-bit BMP files, which store only 5 or 6 bits per channel, colors are widened to 8 bits the same way browsers show them, so the PNG looks as the BMP did.

PNG opens in every browser, editor and operating system, so it is a safe replacement for BMP in almost every case. If the image is a photo you only want to share, [BMP to JPG](/image/bmp-to-jpg/) gives an even smaller file, at the cost of a little detail.
