---
title: Compress JPEG photos, or convert any image to JPEG
description: Make JPG photos smaller at the quality you choose, or with every pixel kept, and convert PNG and other images to JPEG. Your photos never leave your device.
h1: JPEG Compressor
lead: Smaller JPEG photos at the quality you choose, or with every pixel kept.
faq:
  - q: What is the difference between Smaller and Lossless?
    a: The Smaller mode encodes the photo again at the quality you set, which saves the most space. The Lossless mode keeps every pixel and only rewrites how the data is stored, which saves less, typically about 1 to 6 percent.
  - q: Can a JPEG get bigger?
    a: No. If the result would not be smaller than your JPEG, you get the original back.
  - q: Does it remove camera data such as location?
    a: Yes. Exif data, which can include where a photo was taken, is removed. The color profile is kept so colors look the same, and a photo shot on its side still shows the right way up. If the image data cannot be made smaller, it stays as it is and only the metadata is removed.
  - q: What happens to the video in a Motion Photo?
    a: It is removed. Some phones store a short video, or data for HDR screens, after the photo in the same file. Only the photo itself is kept, so keep the original if you want the rest.
  - q: What quality should I use?
    a: 80 suits most photos. Lower values give smaller files with blockier detail. Compare the result with the original before you decide.
  - q: Can I turn a PNG or a screenshot into a JPEG here?
    a: Yes. Any other image becomes a JPEG at the chosen quality, and transparent areas become white, since JPEG has no transparency. For screenshots and graphics, PNG often stays smaller and sharper.
---

## How it works

1. Drop your JPG or JPEG photos onto the page.
2. Keep the Smaller mode and choose a quality, or switch to Lossless to keep every pixel.
3. Download the smaller photos. Each one shows how much it saved.

## Smaller, for the biggest savings

In the Smaller mode the photo is decoded and encoded again at the quality you choose, with an encoder written for this project. It uses its own quantization tables, chooses each block's values for the smallest file at the same visual quality, and builds Huffman tables and progressive scans for each photo. The result is often smaller than mozjpeg's at the same quality.

Use the Smaller mode for photos on a website, in an email or in a document, where a smaller file loads faster and nobody needs the original data. Cameras and phones often save photos at a high quality, so they usually have room to shrink.

## Lossless, for every pixel kept

The Lossless mode keeps every pixel only for JPEG files; any other image still becomes a JPEG at the chosen quality. It keeps the photo's data exactly as it is and rewrites only how it is stored, with Huffman tables made for this photo and progressive scans, as jpegtran does. Savings are typically about 1 to 6 percent, and more for files straight from cameras and simple baseline encoders. Restart markers, which only help a decoder resume after damaged data, are dropped.

The color profile is kept. Exif data is removed, but the orientation is kept, so the photo still shows the right way up. Anything stored after the photo, such as the video of a Motion Photo, is dropped. The result is decoded and compared with the original, and if anything differs or the file is not smaller, you get your original back.

## Other images

Drop a PNG, BMP or any other supported image and it becomes a JPEG at the chosen quality. JPEG suits photos. For screenshots, text and graphics with sharp edges, the [PNG Compressor](/image/compress-png/) usually gives a cleaner and often smaller file.
