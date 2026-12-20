---
title: Compress PNG online without losing quality
description: Make PNG files smaller without changing a single pixel, or shrink them further with lossy mode. Runs in your browser, with no uploads and no limits.
h1: PNG Compressor
lead: Smaller PNG files with exactly the same pixels, right in your browser.
faq:
  - q: Does compressing a PNG change how it looks?
    a: Not in lossless mode. Every result is decoded and compared with the original pixel for pixel before you get it. Only lossy mode, which you choose yourself, changes colors.
  - q: Can a PNG get bigger?
    a: No. If the optimizer cannot make a file smaller, you get the original back unchanged.
  - q: Does it remove metadata?
    a: Text, time and Exif chunks are removed. The color profile, gamma and resolution are kept, so colors look the same as before.
  - q: Which effort should I pick?
    a: Default suits almost every image. Fast searches less and finishes sooner, which helps with a large batch. Max searches hardest and takes the longest, for the last few bytes.
  - q: Should I use lossy mode instead?
    a: For photos and screenshots shown on the web, lossy mode is often about a third of the size and hard to tell apart. Keep lossless for images you will edit again or that must stay exact.
---

## How it works

1. Drop your PNG files onto the page. Large batches are fine.
2. Keep lossless mode for identical pixels, or switch to lossy for a much smaller file. Choose an effort if you want.
3. Download the smaller files. Each one shows how much it saved.

## How a PNG gets smaller

A PNG can store the same picture in several ways: as gray, as a palette of up to 256 colors in different orders, or as full color, with or without an alpha channel. Before compressing, each row of pixels is also run through a filter, and the best filter changes from row to row. Most programs pick one way and one filter strategy and move on.

This optimizer estimates the layouts that keep every pixel, drops those that fall clearly behind, ranks filter strategies for the rest by how well they actually compress, and compresses the best with its own DEFLATE encoder, which searches for a near-optimal encoding instead of the quick one most tools use. The result is decoded and compared with your original pixel for pixel. If anything differs, or the file is not smaller, you get your original back.

## Lossless or lossy

Lossless mode is the safe choice for logos, diagrams, screenshots you will annotate, and anything you will edit again. Nothing about the image changes except its size.

Lossy mode reduces the image to at most 256 colors where you are unlikely to notice, often reaching about a third of the size. It suits photos and screenshots that are only shown on a website. Read more on the [Lossy PNG](/lossy-png/) page.

## Effort

Fast searches less and finishes sooner, which helps when you have many files. Default searches thoroughly and is the right choice for most images. Max searches hardest and takes the longest, for the last few bytes on images you publish once and serve many times.
