---
title: Convert images to Netpbm (PGM, PPM, PAM) online
description: Turn PNG, JPEG, BMP, QOI or TGA images into Netpbm PGM, PPM or PAM files for scientific and command-line tools. Free, private, in your browser.
h1: Convert to Netpbm
lead: Turn any supported image into a simple Netpbm file for scripts and scientific tools.
faq:
  - q: What are PBM, PGM, PPM and PAM?
    a: They are the members of the Netpbm family. PBM holds black and white bitmaps, PGM gray images, PPM color images, and PAM, the newest, can also hold an alpha channel.
  - q: Which Netpbm file will I get?
    a: The smallest one that keeps every pixel. Gray images become PGM, color images become PPM, and images with transparency become PAM. All of them can be read here too, along with PBM.
  - q: Does it keep 16-bit images?
    a: Yes. Netpbm can store 16 bits per channel, so a 16-bit PNG keeps its full depth unless every value fits in 8 bits.
  - q: Why is the file so large?
    a: Netpbm files are not compressed at all. That is the point of the format, which makes them trivial to read, but it also makes them much larger than PNG.
---

## How it works

1. Drop your images onto the page. PNG, JPEG, BMP, QOI and TGA all work.
2. Each image is decoded on your device and written as raw Netpbm, keeping every pixel.
3. Download the files and feed them to your script or tool.

## What Netpbm is

Netpbm is a family of very simple uncompressed image formats. Each file is a short text header, with the width, height and maximum value, followed by the raw samples. There is no compression and almost nothing to parse, so a program can read one in a few lines of code. That simplicity has kept the formats in use for decades in scientific software, image processing research and command-line tools that pass pictures from one program to the next.

The family has four members. PBM stores black and white bitmaps, PGM stores gray images, PPM stores color, and PAM adds more channels such as alpha.

## When to use it

Convert to Netpbm when a tool, a course or a script you are writing expects PGM, PPM or PAM input, or when you want pixels in a form you can read without any image library. For the web or for sharing, use [PNG](/image/compress-png/) instead, which keeps the same pixels in a far smaller file.

## What you get

The converter writes raw, binary Netpbm in the smallest form that keeps every pixel: PGM for gray images, PPM for color, and PAM when any pixel is transparent. Images with 16 bits per channel keep them, unless every value fits in 8 bits. Expect a file about as large as the raw pixels themselves. If you drop a Netpbm file, PBM included, and the new file is not smaller, you get the original back.
