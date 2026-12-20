---
title: Convert PNG to QOI online, lossless and fast
description: Turn PNG images into lossless QOI files that decode very fast, for games, tools and your own code. Free, no uploads, runs entirely in your browser.
h1: PNG to QOI
lead: Turn a PNG into a QOI file, lossless and very fast to decode.
faq:
  - q: Is the QOI file smaller than the PNG?
    a: Usually not. QOI trades size for speed, so its files are typically larger than an optimized PNG. Choose it when fast loading or simple code matters more than size.
  - q: Do I lose any quality?
    a: Not for ordinary 8-bit PNG images, which keep every pixel. QOI stores 8 bits per channel, so a 16-bit PNG is reduced to 8 bits.
  - q: Does QOI keep transparency?
    a: Yes. When any pixel of the PNG is transparent, the QOI file keeps an alpha channel. Otherwise it is written without one.
  - q: Can I open QOI files in my browser?
    a: Most browsers and viewers do not open QOI yet. It is meant for programs that load it themselves. To share an image, keep it as PNG.
---

## How it works

1. Drop your PNG files onto the page.
2. Each image is decoded on your device and written as QOI, keeping every pixel.
3. Download the QOI files for your game, app or tool.

## Why convert PNG to QOI

PNG compresses well, but decoding it takes real work: inflating the compressed data and undoing a filter on every row. QOI, the Quite OK Image Format, skips most of that. It stores each pixel as a run, a reference to a recent color, or a small difference from the pixel before, so reading it is very fast and the code to do it is short.

That makes QOI a good fit for game assets loaded at start, image sequences a program writes and reads many times, and projects where you would rather not depend on a PNG library. If you are writing your own image loader, QOI is also one of the easiest formats to start with.

## What to expect

The QOI file will usually be larger than your PNG, especially when the PNG was already optimized. That is the trade for speed. Every 8-bit pixel is kept exactly, and the file is RGBA when some pixel is transparent and RGB otherwise. A 16-bit PNG is reduced to 8 bits per channel.

To turn QOI files back into PNG for sharing, use [QOI to PNG](/qoi-to-png/), which keeps the same pixels.
