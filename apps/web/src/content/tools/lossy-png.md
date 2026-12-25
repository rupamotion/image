---
title: Reduce PNG file size with lossy compression
description: Shrink PNG files to about a third of their size by reducing them to 256 colors, with a quality slider. Runs in your browser; images stay on your device.
h1: Lossy PNG
lead: Much smaller PNG files that look the same, with a quality you control.
faq:
  - q: How much smaller will my PNG get?
    a: It depends on the image, but a third of the original size is common for photos and screenshots. Simple graphics with few colors save less, because they were small already.
  - q: Will I see a difference?
    a: At the default quality of 80, most people cannot tell the result from the original. Lower values give smaller files, with visible banding in smooth gradients.
  - q: What happens if the image needs more than 256 colors?
    a: If 256 colors cannot reach the quality you chose, the image stays lossless, so you never get a result worse than you asked for.
  - q: Does lossy PNG keep transparency?
    a: Yes. Palette entries can be partly or fully transparent, so soft edges and shadows are kept.
  - q: Is it still a normal PNG?
    a: Yes. It is a standard palette PNG that every browser, editor and operating system can open.
---

## How it works

1. Drop your PNG files, or other images you want as PNG.
2. Set the quality. 80 is the default and suits most images.
3. Download the result, which is a normal PNG that opens everywhere.

## Why fewer colors means a smaller file

A full-color PNG can use millions of colors, and storing each pixel's color takes several bytes. A palette PNG stores a list of at most 256 colors once, and then only a single byte or less per pixel. That alone shrinks the data, and it also compresses far better.

The hard part is choosing the colors. The palette is picked where your eyes are most sensitive, in smooth areas such as skies and soft gradients, rather than in busy textures where small changes go unnoticed. Where a color falls between two palette entries, gentle dithering mixes them so that gradients stay smooth. Then the palette is made as small as the quality allows: 256 colors, then 128, and so on, as long as the result still reaches the quality you set.

## Choosing a quality

The quality slider sets how close the result must stay to the original. At 80 the difference is hard to see. Lower values give smaller files, at the risk of banding in gradients. Higher values keep more detail, and more images stay lossless because 256 colors cannot reach them.

Lossy PNG works best for photos, screenshots and illustrations shown on the web. Keep the lossless [PNG Compressor](/image/compress-png/) for images you will edit again, and for pixel art and diagrams that must stay exact. For photos with no transparency, a [JPEG](/image/compress-jpeg/) is often smaller still.
