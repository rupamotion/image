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
2. Choose a quality. Start at the default of 80 and go lower only if you need a smaller file.
3. Download the JPG files and compare their size with the originals.

## When a JPG makes sense

PNG keeps every pixel exactly, which is perfect for graphics but costly for photos. A photo saved as PNG, for example a camera picture exported from an editor or a screenshot of a video, can be many times larger than it needs to be. JPEG is made for that kind of image: it discards fine detail you hardly see and keeps the file small, which matters for websites, email attachments and upload forms with size limits.

For screenshots of text, logos, icons and diagrams, the opposite is true. Sharp edges and flat colors are where JPEG shows blocky artifacts, and PNG often compresses them better anyway. For those images, keep the PNG and use the [PNG Compressor](/image/compress-png/), or [Lossy PNG](/image/lossy-png/) for a much smaller file that keeps sharp edges and transparency.

## What you get

Your PNG goes through the same in-house encoder as the [JPEG Compressor](/image/compress-jpeg/), at the quality you choose.

Leaving PNG means giving a few things up. Transparent and partly transparent areas are blended over white, so a logo on a transparent background ends up in a white box. A 16-bit PNG is rounded to 8 bits per channel, the most JPEG stores. Text and other metadata are not carried over, but the color profile is, so colors look the same. And the exact pixels are gone for good: if you might edit the image again, keep the PNG as well. A gray PNG stays gray and is stored with a single channel, which keeps the JPEG smaller.
