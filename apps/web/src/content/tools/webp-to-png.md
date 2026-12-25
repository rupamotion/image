---
title: Convert WebP to PNG online, free and lossless
description: Turn WebP images into PNG files that keep every pixel and the transparency, for apps that do not open WebP. Runs in your browser, nothing uploaded.
h1: WebP to PNG
lead: Turn a WebP into a PNG that keeps every pixel and the transparency.
faq:
  - q: Why is the PNG larger than my WebP?
    a: A lossy WebP throws detail away to stay small, while a PNG keeps every pixel of what the WebP shows. For photos, the PNG can be several times larger. That is expected.
  - q: Is anything lost?
    a: No. The PNG shows exactly the pixels the WebP shows, including transparency. The color profile is kept; Exif and other metadata are not carried over.
  - q: Can I convert an animated WebP?
    a: Not yet. Animated WebP files are refused rather than flattened to one frame.
  - q: Why convert at all?
    a: Some older programs, editors and upload forms do not accept WebP. A PNG opens almost everywhere.
---

## How it works

1. Drop your WebP images onto the page.
2. Each one is decoded on your device and written as a PNG.
3. Download the PNG files, one by one or together as a ZIP.

## What you get

The WebP is decoded by a well-tested decoder and written as a PNG by our own encoder, which picks the smallest layout that keeps every pixel: gray when the image is gray, a palette when it has few colors, and an alpha channel only when some pixel is transparent. It then tries several filter strategies and its own compressor and keeps the smallest file.

## When a PNG is the right choice

PNG is the safest format for images that must stay exact: screenshots you want to annotate, logos and icons you will place on other backgrounds, and graphics you plan to edit again. Every editor and almost every program opens it, and saving a PNG again never loses anything. A WebP decoded once and kept as a PNG can be opened, edited and saved as often as you like without getting worse.

## Keeping files small

If you only need a smaller image for the web, there is no need to leave WebP: the [WebP Compressor](/image/compress-webp/) makes WebP files smaller directly. For photos that must be JPEG, [WebP to JPG](/image/webp-to-jpg/) gives a much smaller file than a PNG.
