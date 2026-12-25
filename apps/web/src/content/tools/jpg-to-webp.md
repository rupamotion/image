---
title: Convert JPG to WebP online at the quality you choose
description: Turn JPG photos into smaller WebP files at the quality you choose, right in your browser. Your photos are never uploaded. Free, with no sign up.
h1: JPG to WebP
lead: Turn a JPG photo into a smaller WebP, at the quality you choose.
faq:
  - q: Will the WebP be smaller than my JPG?
    a: Usually, at a similar quality. Photos straight from a camera or phone, which are saved at a high quality, often shrink the most. If a file comes out larger, choose a lower quality or keep the JPG.
  - q: Does converting lose quality?
    a: Yes, a little. The JPG is decoded and encoded again, so some detail is lost a second time. At quality 80 the difference is hard to see.
  - q: What about Lossless?
    a: Lossless keeps every decoded pixel, which makes the WebP much larger than the JPG. It only makes sense when an exact copy matters more than size.
  - q: Is camera data kept?
    a: No. Exif data, which can include where a photo was taken, is not carried over, and neither is the video of a Motion Photo. The color profile is kept, so colors look the same.
---

## How it works

1. Drop your JPG or JPEG photos onto the page.
2. Choose a quality. Start at the default of 80 and compare.
3. Download the WebP files and check how much each one saved.

## Why convert photos to WebP

WebP's lossy mode predicts each block of a photo from the pixels around it and codes only what is left, which often keeps the same look in fewer bytes than JPEG, and it smooths the edges between blocks where JPEG would show them. Every current browser shows WebP, so it suits photos on websites, where smaller files load faster.

## What you get

The photo is decoded on your device and encoded by a WebP encoder written for this project. It weighs error against size for every block, quantizes smooth areas more finely than busy ones, where loss hides, and picks the strength of the deblocking filter that looks closest to your photo. Photos shot on their side are turned upright first.

## When to keep the JPG

If you only want a smaller JPG, for an upload form that does not accept WebP for example, use the [JPEG Compressor](/image/compress-jpeg/) instead: it can even make a JPG smaller without changing a single pixel.
