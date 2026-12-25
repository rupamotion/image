---
title: Convert PNG to QOI online, lossless and fast
description: Turn PNG images into lossless QOI files that decode very fast, for games, tools and your own code. Free, no uploads, runs entirely in your browser.
h1: PNG to QOI
lead: Turn a PNG into a QOI file, lossless and very fast to decode.
faq:
  - q: Why is the QOI file larger than my PNG?
    a: QOI trades size for speed, and an optimized PNG is usually smaller. A PNG stored as gray or as a palette grows the most, because QOI always stores full RGB or RGBA pixels.
  - q: What do I lose by leaving PNG?
    a: Not the pixels of an ordinary 8-bit PNG, which are kept exactly. A 16-bit PNG is reduced to 8 bits per channel, and a color profile, gamma or text in the PNG is not carried over.
  - q: Does QOI keep the transparency of my PNG?
    a: Yes. When any pixel of the PNG is transparent, the QOI file keeps an alpha channel. Otherwise it is written without one.
  - q: Can I still share the QOI file?
    a: Most browsers and viewers do not open QOI yet. It is meant for programs that load it themselves, so keep the PNG for sharing.
---

## How it works

1. Drop your PNG files onto the page.
2. Each PNG is decoded on your device and its pixels are written as QOI.
3. Download the QOI files for your game, app or tool.

## Why leave PNG for QOI

PNG compresses well, but reading it takes real work: inflating the compressed data and undoing a filter on every row. That work adds up when a game loads hundreds of sprites at start, or a tool reads the same frames again and again. [QOI](/image/convert-to-qoi/) skips most of it, so it decodes much faster and the code to read it is short, which also spares your project a PNG library.

## What you give up

Size, mostly. The QOI file is usually larger than your PNG, and the gap is widest when the PNG was optimized. PNG can store an image as gray, or as a palette with 1, 2, 4 or 8 bits per pixel. QOI cannot: every pixel becomes full RGB, or RGBA when some pixel is transparent. So icons, pixel art and [lossy PNG](/image/lossy-png/) files grow the most.

A 16-bit PNG is reduced to 8 bits per channel, the most QOI stores. Extras such as a color profile, gamma or text are not carried over, and most browsers cannot show the result. Keep the PNG as your master copy, and use [QOI to PNG](/image/qoi-to-png/) if you ever need one back.
