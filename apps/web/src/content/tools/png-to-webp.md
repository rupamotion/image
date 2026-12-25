---
title: Convert PNG to WebP online, lossless or smaller
description: Turn PNG images into WebP files that keep every pixel, or smaller lossy ones at the quality you choose. Transparency is kept. Runs in your browser.
h1: PNG to WebP
lead: Turn a PNG into a WebP that keeps every pixel, or a smaller lossy one.
faq:
  - q: Will the WebP be smaller than my PNG?
    a: Usually. A lossless WebP is often a fifth to a third smaller than the PNG, and a lossy one far smaller still for photos. If you want to stay with PNG, the PNG Compressor makes the PNG itself smaller.
  - q: Is the transparency of my PNG kept?
    a: Yes, in both modes, and exactly. Partly transparent pixels stay partly transparent.
  - q: Is Lossless really lossless?
    a: Yes, for 8-bit PNGs. Every pixel is kept and the result is checked against your PNG before you get it. A 16-bit PNG is rounded to 8 bits per channel, the most WebP stores.
  - q: When should I choose Smaller?
    a: For photos saved as PNG, where a lossy WebP at quality 80 looks the same and is many times smaller. For text, icons and flat graphics, keep Lossless.
---

## How it works

1. Drop your PNG files onto the page.
2. Keep Lossless to keep every pixel, or choose Smaller and a quality.
3. Download the WebP files. Each row shows the size before and after.

## Lossless, for graphics and screenshots

PNG and lossless WebP both keep every pixel, but WebP has more ways to predict a pixel from its neighbors, can reuse colors it has seen recently and copy pixels from anywhere above, which suits screenshots and user interfaces. Our encoder tries a palette for images with few colors and prediction with color transforms for the rest, and keeps whichever is smallest.

## Smaller, for photos

A photo saved as PNG carries much more data than anyone can see. In the Smaller mode it becomes a lossy WebP at the quality you choose, with its transparency stored losslessly beside it. This is the mode to use for pictures on a website when the PNG came out of a camera, an editor or a screenshot of a video.

## What you give up

Text and other metadata in the PNG are not carried over, and a 16-bit PNG becomes 8 bits per channel. The color profile is kept, so colors look the same. If you need to edit the image again later, keep the PNG as well.
