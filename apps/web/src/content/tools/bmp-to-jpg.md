---
title: Convert BMP to JPG online for much smaller photos
description: Turn large BMP images into small JPG files at the quality you choose, ready for email and the web. Free, no uploads, runs entirely in your browser.
h1: BMP to JPG
lead: Turn a large BMP into a small JPG, at the quality you choose.
faq:
  - q: How much smaller will the JPG be?
    a: Usually many times smaller. BMP stores every pixel without compression, while JPEG is built to make photos small, so photos in particular shrink a lot.
  - q: Will I lose quality?
    a: A little, as with any JPEG. At the default quality of 80 the difference is hard to see on photos. If you need every pixel exactly, choose BMP to PNG instead.
  - q: Does it keep transparency?
    a: No. JPEG has no transparency, so transparent pixels of a 32-bit BMP are blended over white.
  - q: Which BMP files can it read?
    a: Palette images, 16, 24 and 32-bit color, bit fields and RLE compressed files, with the usual Windows and OS/2 headers. BMP files that embed JPEG or PNG data are not supported.
---

## How it works

1. Drop your BMP files onto the page.
2. Choose a quality. 80 is the default and suits most photos.
3. Download the JPG files, ready to send or upload.

## Why JPG suits photos

BMP keeps every pixel uncompressed, so a single photo can take many megabytes. That suits old Windows programs, but not an email, a chat message or a website. JPEG was designed for photos: it keeps what the eye notices, discards fine detail it hardly sees, and often makes a photo many times smaller than its BMP.

Choose BMP to JPG for photos, scans of photos and other images with soft detail, when a small file matters more than exact pixels. For screenshots, text, diagrams and pixel art, JPEG adds blocky artifacts around sharp edges. Those are better as [BMP to PNG](/image/bmp-to-png/), which keeps every pixel and still makes the file much smaller.

## What you get

The bitmap goes through the same in-house encoder as the [JPEG Compressor](/image/compress-jpeg/), at the quality you choose.

Most BMP files are plain 24-bit color, which is exactly what JPEG expects. A 32-bit BMP may carry an alpha channel, and its transparent pixels are blended over white. Many programs write a 32-bit BMP whose alpha is zero everywhere without meaning it, so such an alpha channel is treated as fully opaque and your picture does not turn white. Palette BMPs with 1, 4 or 8 bits per pixel are often icons or diagrams, which usually stay sharper as PNG. A bitmap with only gray pixels becomes a gray JPEG with a single channel.

Want to go smaller still? Lower the quality a little and compare the result with the original before you download it.
