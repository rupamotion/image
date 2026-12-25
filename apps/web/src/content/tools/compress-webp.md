---
title: Compress WebP images online, lossy or lossless
description: Make WebP images smaller at the quality you choose, or keep every pixel, and turn other images into WebP. Free and private, it runs in your browser.
h1: WebP Compressor
lead: Smaller WebP images at the quality you choose, or with every pixel kept.
faq:
  - q: What is the difference between Smaller and Lossless?
    a: Smaller encodes the image again at the quality you set, which saves the most space. Lossless never changes a pixel. A lossless WebP is coded again more tightly, and a lossy WebP keeps its image data and only loses metadata.
  - q: Can a WebP get bigger?
    a: No. If the result would not be smaller than your file, you get the original back.
  - q: Is transparency kept?
    a: Yes. Transparent areas are stored exactly in both modes, also when the colors are compressed with loss.
  - q: Are animated WebP files supported?
    a: Not yet. Animated WebP files are refused rather than flattened to one frame.
  - q: Does it remove camera data such as location?
    a: Yes. Exif and XMP data are removed. The color profile and the orientation are kept, so the image looks the same. If the image data cannot be made smaller, it stays as it is and only the metadata is removed.
---

## How it works

1. Drop your WebP images onto the page.
2. Keep the Smaller mode and choose a quality, or switch to Lossless to keep every pixel.
3. Download the smaller files. Each row shows how much it saved.

## Smaller, for the biggest savings

In the Smaller mode the image is decoded and encoded again as a lossy WebP at the quality you choose. The encoder was written for this project: it picks a prediction for every block of the picture by weighing the error against the bits it costs, gives smooth areas a finer quantizer than busy ones, where loss hides better, fits its probabilities to each image and tries several strengths of the deblocking filter, keeping the one that looks closest to the original. Quality numbers mean about what they mean in cwebp, so 80 suits most photos.

## Lossless, for every pixel kept

A lossless WebP is coded again with our own lossless encoder, which tries a palette, prediction and color transforms, finds repeated runs of pixels and builds its codes for each part of the image. The result is decoded and compared with the original before you get it. A lossy WebP cannot be made smaller without new loss, so in this mode it keeps its image data exactly: metadata goes, and the transparency channel is coded again when that makes it smaller.

## Other images

Drop a PNG, JPEG or any other supported image and it becomes a WebP: lossy in the Smaller mode, lossless in the Lossless mode. For a page made for that, see [Convert to WebP](/image/convert-to-webp/).
