---
title: Compress PNG online, or convert any image to PNG
description: Make PNG files smaller with every pixel kept, or with 256 colors, and convert JPG, BMP and other images to PNG. Runs in your browser, with no uploads.
h1: PNG Compressor
lead: Smaller PNG files with exactly the same pixels, right in your browser.
faq:
  - q: Does compressing a PNG change how it looks?
    a: Not in the Lossless mode. Every result is decoded and compared with the original pixel for pixel before you get it. Only the 256 colors mode, which you choose yourself, changes colors.
  - q: Can a PNG get bigger?
    a: No. If the optimizer cannot make a file smaller, you get the original back unchanged.
  - q: Does it remove metadata?
    a: Yes. Text, time and Exif data are removed. The color profile, gamma, resolution and orientation are kept, so the image looks the same as before. If the image data cannot be made smaller, it stays as it is and only the metadata is removed.
  - q: Which effort should I pick?
    a: Default suits almost every image. Fast searches less and finishes sooner, which helps with a large batch. Max searches hardest and takes the longest, for the last few bytes.
  - q: Should I use 256 colors instead?
    a: For photos and screenshots shown on the web, the 256 colors mode is often about a third of the size and hard to tell apart. Keep Lossless for images you will edit again or that must stay exact.
  - q: Can I turn a JPG or another image into a PNG here?
    a: Yes. JPG, BMP, QOI, TGA and Netpbm files become PNG. A photo can come out larger as PNG than it was as JPG, so for photos try the JPEG Compressor instead.
---

## How it works

1. Drop your PNG files onto the page, one or many. Each file is read into memory and compressed in this tab, so a very large batch takes a while.
2. Keep Lossless for identical pixels, or switch to 256 colors for a much smaller file. Choose an effort if you want.
3. Download the smaller files. Each one shows how much it saved.

## How a PNG gets smaller

A PNG can store the same picture in several ways: as gray, as a palette of up to 256 colors in different orders, or as full color, with or without an alpha channel. Before compressing, each row of pixels is also run through a filter, and the best filter changes from row to row. Most programs pick one way and one filter strategy and move on.

This optimizer estimates the layouts that keep every pixel, drops those that fall clearly behind, ranks filter strategies for the rest by how well they actually compress, and compresses the best with its own DEFLATE encoder, which searches for a near-optimal encoding instead of the quick one most tools use. The result is decoded and compared with your original pixel for pixel. If anything differs, or the file is not smaller, you get your original back.

## Lossless or 256 colors

The Lossless mode is the safe choice for logos, diagrams, screenshots you will annotate, and anything you will edit again. Nothing about the image changes except its size.

The 256 colors mode reduces the image to at most 256 colors where you are unlikely to notice, often reaching about a third of the size. It suits photos and screenshots that are only shown on a website. Read more on the [Lossy PNG](/image/lossy-png/) page.

## Effort

Fast searches less and finishes sooner, which helps when you have many files. Default searches thoroughly and is the right choice for most images. Max searches hardest and takes the longest, for the last few bytes on images you publish once and serve many times.

## Other images

Drop a JPG, BMP, QOI, TGA or Netpbm file and it becomes a PNG. In the Lossless mode every pixel is kept, but a photo can come out larger as PNG than it was as JPG, because PNG keeps every pixel exactly. For photos, the [JPEG Compressor](/image/compress-jpeg/) usually gives a much smaller file.
