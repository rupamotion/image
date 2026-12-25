---
title: Convert TGA to PNG online, lossless and private
description: Turn TGA (Targa) textures and renders into PNG files that every browser and editor opens, with every pixel and the alpha channel kept. In your browser.
h1: TGA to PNG
lead: Turn a TGA texture or render into a PNG that opens everywhere, with every pixel kept.
faq:
  - q: Will I lose quality converting TGA to PNG?
    a: No. PNG is lossless, so every pixel is kept exactly, and each PNG is checked against the decoded image before you get it.
  - q: Does it keep the alpha channel?
    a: Yes. A TGA with transparency becomes a PNG with transparency. An alpha channel that is zero everywhere is treated as no transparency, since some programs write an unused alpha channel that way.
  - q: Which TGA files can it read?
    a: True color, gray and color-mapped TGA files, uncompressed or run-length encoded, including 15 and 16-bit color.
  - q: My file was not recognised. Why?
    a: TGA files have no signature, so they are recognised by the .tga extension. Make sure the file name ends in .tga before you drop it.
---

## How it works

1. Drop your TGA files onto the page. Make sure their names end in `.tga`.
2. Each image is decoded on your device and saved as a PNG with exactly the same pixels.
3. Download the PNG files to share, preview or put on the web.

## TGA and PNG

TGA, also called Targa, is a long-standing format of game development, 3D modeling and video work. Renderers and texture tools write it because it is simple and carries an alpha channel. Outside those tools, though, TGA is awkward: browsers do not show it, many viewers ignore it, and its files are often large, since its run-length compression does little for detailed images.

PNG keeps the same pixels and the same transparency, opens in every browser and editor, and compresses much better. Converting is the easy way to show a texture to someone, put a render on a web page, or keep a smaller copy of your work.

## What you get

The PNG is written by the same optimizer as the [PNG Compressor](/image/compress-png/), and checked pixel for pixel. If you need TGA again later, [Convert to TGA](/image/convert-to-tga/) gives the same pixels back.

TGA files can store their rows from the bottom up or from right to left. The converter reads the file's origin and writes the PNG the right way round. Color-mapped TGA files with 256 colors or fewer can become palette PNGs, and 15 and 16-bit TGA colors are widened to 8 bits per channel. An alpha channel that is zero everywhere is treated as no transparency, so a texture whose alpha was never filled in does not turn invisible.

Because TGA files have no signature at the start, they are recognised by the `.tga` extension. A file renamed to something else may not be read as TGA.
