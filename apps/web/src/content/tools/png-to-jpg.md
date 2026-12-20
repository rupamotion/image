---
title: Convert PNG to JPG online at the quality you choose
description: Turn PNG images into JPG files at the quality you choose, with transparent areas filled in white. Free and private, it runs in your browser.
h1: PNG to JPG
lead: Turn a PNG into a smaller JPG photo, at the quality you choose.
faq:
  - q: Will my JPG be smaller than the PNG?
    a: For photos, usually much smaller. For screenshots, text and flat graphics, the PNG is often smaller and sharper already, so converting may not help.
  - q: What happens to transparent areas?
    a: JPEG has no transparency, so transparent and partly transparent pixels are blended over white.
  - q: What quality should I choose?
    a: 80 suits most photos and is hard to tell from the original. Lower values give smaller files with blockier detail, and higher values keep more detail in a larger file.
  - q: Is it lossless?
    a: No. JPEG always discards some detail to save space. If you need exact pixels, keep the PNG and make it smaller with the PNG Compressor instead.
---

## How it works

1. Drop your PNG files onto the page.
2. Choose a quality. 80 is the default and suits most photos.
3. Download the JPG files and compare their size with the originals.

## When a JPG makes sense

PNG keeps every pixel exactly, which is perfect for graphics but costly for photos. A photo saved as PNG, for example a camera picture exported from an editor or a screenshot of a video, can be many times larger than it needs to be. JPEG is made for that kind of image: it discards fine detail you hardly see and keeps the file small, which matters for websites, email attachments and upload forms with size limits.

For screenshots of text, logos, icons and diagrams, the opposite is true. Sharp edges and flat colors are where JPEG shows blocky artifacts, and PNG often compresses them better anyway. For those images, keep the PNG and use the [PNG Compressor](/compress-png/), or [Lossy PNG](/lossy-png/) for a much smaller file that keeps sharp edges and transparency.

## What you get

The image is encoded with an in-house JPEG encoder at the quality you choose. It uses its own quantization tables, tunes each block for the smallest file at the same visual quality, and writes Huffman tables and progressive scans made for the image. Gray images are stored with a single channel, which saves more.

JPEG has no transparency, so any transparent areas are filled with white. If your PNG has a transparent background that must stay transparent, JPEG is the wrong format.
