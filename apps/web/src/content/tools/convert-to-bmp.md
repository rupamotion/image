---
title: Convert images to BMP online, free and private
description: Turn PNG, JPEG, QOI, TGA or Netpbm images into BMP files for older Windows software. Runs in your browser, with no uploads and no limits.
h1: Convert to BMP
lead: Turn any supported image into a BMP file that older software can open.
faq:
  - q: Why is my BMP file so large?
    a: BMP stores every pixel without compression, so a photo can be many times larger than the same image as JPEG or PNG. That is expected, and it is also why BMP is so easy for any program to read.
  - q: Which images can I convert to BMP?
    a: PNG, JPEG, QOI, TGA and Netpbm files, and BMP files too. A BMP is written again in a plain uncompressed layout that almost every program reads, and if that is not smaller, you get the original back.
  - q: Does converting a JPEG to BMP improve it?
    a: No. The BMP keeps exactly the pixels decoded from the JPEG, artifacts included. It only stores them without compression, so the file gets much larger.
  - q: Does the BMP keep transparency?
    a: Yes. If any pixel is transparent, the file is written as 32-bit BMP with alpha. Some older programs ignore the alpha channel and show those areas as solid color.
---

## How it works

1. Drop your images onto the page. PNG, JPEG, QOI, TGA and Netpbm all work.
2. Each image is decoded on your device and written as an uncompressed BMP.
3. Download the BMP files and open them in the program that needs them.

## What BMP is

BMP, or bitmap, is the image format that has been part of Windows since its early days. It stores pixels without compression, which makes files large, but it also means almost every program on every system can read them. Older Windows software, and many simple programs and programming tutorials, expect BMP and nothing else.

## When to use it

Convert to BMP when a program asks for it: a legacy editor, a game or tool that only reads bitmaps, or code you are writing that should read pixels without a decoder. For sharing, websites or storage, BMP is the wrong choice. Use the [PNG Compressor](/image/compress-png/) for exact pixels in a much smaller file, or the [JPEG Compressor](/image/compress-jpeg/) for photos.

## What you get

The converter writes the smallest BMP layout that keeps every pixel: an 8-bit gray palette for gray images, 24-bit color for ordinary images, and 32-bit color with alpha only when some pixel is transparent.

How much the file grows depends on what you start from. A JPEG photo grows the most, since JPEG is by far the most compact format here. TGA, QOI and PNG files grow less, and Netpbm files stay about the same size, since they are uncompressed too. Images with 16 bits per channel, which PNG and Netpbm can hold, are reduced to 8 bits. Color profiles are not carried over.
