---
title: Compress and convert images online, privately
description: Make PNG, JPEG and WebP files smaller and convert between them and BMP, QOI, TGA and Netpbm. Free, no uploads, it all runs in your browser.
h1: Compress and convert images in your browser
lead: Smaller PNG, JPEG and WebP files, and conversion between seven formats. Your images never leave your device.
faq:
  - q: Are my images uploaded?
    a: No. The compressor is WebAssembly that runs on your device. Security policies on the page and on the converter make your browser block requests to any other site. The code for each format loads the first time you use it, from this site only.
  - q: Is it free?
    a: Yes. There are no accounts and no limit on the number of files, and the code is open source under the MIT license. One image can have up to 70 megapixels, if your device has the memory for it.
  - q: Which formats can I use?
    a: PNG, JPEG, WebP, BMP, QOI, TGA and Netpbm, both as the image you drop and as the file you get. Netpbm files can be PBM, PGM, PPM or PAM when you drop them, and you get PGM, PPM or PAM. Animated WebP, GIF and AVIF are not supported yet.
  - q: Is metadata such as the location removed?
    a: Yes. Exif data, text and dates are not in the new file, while the color profile is kept between PNG, JPEG and WebP and photos stay the right way up. A file that comes back unchanged, because it could not be made smaller, still has its metadata.
  - q: Will my file get bigger?
    a: Never when the format stays the same. If a file cannot be made smaller in its own format, you get the original back, whatever the format. Converting to another format can give a larger file, for example a JPG photo saved as PNG.
  - q: Is there a command-line version?
    a: Yes. Run npx @rupamotion/image in a terminal to use the same engine on your own machine, and the @rupamotion/image package brings it to Node and the browser.
---

## How it works

1. Drop one image or many onto the page, or pick them from your device.
2. Choose the format you want back. Keep PNG as PNG or JPEG as JPEG to make the file smaller, or pick another format to convert.
3. Download the results. Each row shows the new size next to the original, so you can see what you saved.

## Compress without surprises

The [PNG Compressor](/image/compress-png/) makes PNG files smaller without changing a single pixel. It tries the different ways a PNG can store an image, compresses each with its own encoder, then decodes the result and checks it against the original before you get it. For pictures shown on the web, [Lossy PNG](/image/lossy-png/) goes further by reducing the image to at most 256 colors, which often brings it to about a third of the size.

The [JPEG Compressor](/image/compress-jpeg/) encodes photos again at the quality you choose, or, in the Lossless mode, rewrites a JPEG so that it is smaller with exactly the same pixels. Either way, and in every other tool too, a file is never larger when the format stays the same: if the result would not be smaller, you get the original back.

## Convert between formats

Every tool reads PNG, JPEG, WebP, BMP, QOI, TGA and Netpbm. Pick a single conversion, such as [JPG to PNG](/image/jpg-to-png/) or [PNG to JPG](/image/png-to-jpg/), or one of the converters for [BMP](/image/convert-to-bmp/), [QOI](/image/convert-to-qoi/), [TGA](/image/convert-to-tga/) and [Netpbm](/image/convert-to-netpbm/). Each page explains what the format is good for and what to expect from the file you get.

## Private by design

Nothing is uploaded. The code runs in your browser as WebAssembly, and your browser blocks both the page and the converter from contacting any other site, so your images stay on your device. There is no account to make, no tracking, no watermark and no daily limit.

You do not have to take our word for it: the [source code is on GitHub](https://github.com/rupamotion/image). The same engine also runs [in your terminal](/image/docs/cli/), [in JavaScript](/image/docs/javascript/) and [in Rust](/image/docs/rust/).
