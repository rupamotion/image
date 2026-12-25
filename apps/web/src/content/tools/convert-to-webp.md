---
title: Convert images to WebP online, free and private
description: Turn PNG, JPEG and other images into WebP files, lossy at the quality you choose or lossless. Nothing is uploaded; it all runs in your browser.
h1: Convert to WebP
lead: Turn any supported image into a smaller WebP file, lossy or lossless.
faq:
  - q: Should I choose Smaller or Lossless?
    a: Smaller suits photos and is usually far smaller than a JPEG or PNG of the same picture. Lossless keeps every pixel, which suits screenshots, logos and graphics, and is usually smaller than the PNG.
  - q: Do browsers support WebP?
    a: Yes. Every current browser shows WebP images, so you can use them on websites and in most apps.
  - q: Is transparency kept?
    a: Yes, in both modes. A lossy WebP stores its transparency losslessly, so edges stay clean.
  - q: Which images can I convert?
    a: PNG, JPEG, BMP, QOI, TGA and Netpbm images. Animated images are not supported yet.
---

## How it works

1. Drop your images onto the page.
2. Choose Smaller with a quality for photos, or Lossless for graphics.
3. Download the WebP files and compare their size with the originals.

## Why WebP

WebP was made for the web. A lossy WebP keeps a photo looking the same in fewer bytes than a JPEG at a similar quality, and unlike JPEG it can be transparent. A lossless WebP keeps every pixel, like a PNG, and is usually smaller than the PNG of the same image. That makes it a good default for pictures on a website, where every kilobyte adds to the time a page takes to load.

## What you get

Both encoders were written for this project. Lossy files choose a prediction for each block of the picture by weighing error against size, use finer steps in smooth areas, where loss shows most, and keep the loop filter strength that looks closest to your image. Lossless files try a palette, prediction and color transforms and find repeated pixels, then the result is decoded and checked against your image.

A 16-bit image is rounded to 8 bits per channel, the most WebP stores. The color profile of a PNG or JPEG is kept, so colors look the same. Metadata, such as where a photo was taken, is not carried over. Everything runs on your device: the images are never uploaded.
