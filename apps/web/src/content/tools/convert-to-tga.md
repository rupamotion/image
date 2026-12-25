---
title: Convert images to TGA for games and 3D tools
description: Turn PNG, JPEG, BMP, QOI or Netpbm images into TGA files for game engines, 3D and video tools. Lossless, free, and runs entirely in your browser.
h1: Convert to TGA
lead: Turn any supported image into a TGA file for games, 3D and video work.
faq:
  - q: What is a TGA file?
    a: TGA, short for Truevision TGA and also called Targa, is an old and simple raster format. It is still common in game development, 3D modeling and video tools, which value its straightforward layout and alpha channel.
  - q: Does the TGA keep transparency?
    a: Yes. When any pixel is transparent, the file is written as 32-bit TGA with alpha, so textures keep their transparent areas.
  - q: Are the TGA files compressed?
    a: They use run-length encoding, the simple lossless compression built into the format. It shrinks flat areas well but photos much less, so expect files larger than PNG.
  - q: Why does the .tga extension matter?
    a: TGA files have no signature at the start, so programs recognise them by the .tga extension. Keep that extension when you rename or move the file.
---

## How it works

1. Drop your images onto the page. PNG, JPEG, BMP, QOI and Netpbm all work.
2. Each image is decoded on your device and written as a TGA file, keeping every pixel.
3. Download the TGA files and import them into your engine or editor.

## What TGA is

TGA, also known as Targa, was created by Truevision for its graphics cards and became a standard way to move images between graphics programs. Its layout is simple, it supports an alpha channel, and many game engines, 3D modeling packages and video tools still read and write it.

Unlike most formats, a TGA file has no signature that says what it is. Programs, this one included, recognise TGA files by the `.tga` extension, so keep it when you save or rename them.

## When to use it

Convert to TGA when a game engine, 3D tool or video program asks for it, or when a team's pipeline is built around it. For the web, sharing or storage, a [PNG](/image/compress-png/) keeps the same exact pixels in a smaller file that every browser can show.

## What you get

The converter writes run-length encoded TGA in the smallest layout that keeps every pixel: gray for gray images, 24-bit color for ordinary images, and 32-bit color with alpha when some pixel is transparent. Images with 16 bits per channel are reduced to 8 bits. A side of the image can be at most 65,535 pixels, the largest TGA allows. If you drop a TGA file and the new one is not smaller, you get the original back.
