---
name: Rust
title: Rust crate guide | Rupamotion Image
description: Use the rupamotion-image crate to optimize, convert, decode and encode images in Rust, with only the formats you need.
h1: Rust
lead: The rupamotion-image crate takes bytes and returns bytes. It has no unsafe code and does no I/O of its own.
order: 4
---

## Add the crate

```sh
cargo add rupamotion-image
```

It needs Rust 1.100 or newer.

## Optimize a file

```rust
use rupamotion_image::{Limits, OptimizeOptions, optimize};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::fs::read("photo.png")?;

    // Without `with_quality`, every pixel is kept.
    let options = OptimizeOptions::default().with_quality(80);
    let smaller = optimize(&input, &options, &Limits::default())?;
    std::fs::write("photo.min.png", smaller)?;
    Ok(())
}
```

`optimize` accepts PNG, JPEG and WebP. It returns the input unchanged when it cannot be made smaller. It removes text, time and Exif data unless you add `.with_keep_metadata(true)`; the color profile and the orientation always stay.

## Convert a file

`convert` detects the source format and uses default settings:

```rust
use rupamotion_image::{Format, Limits, convert};

fn to_png(input: &[u8]) -> rupamotion_image::Result<Vec<u8>> {
    convert(input, Format::Png, &Limits::default())
}
```

To choose the quality or effort, use `convert_with`:

```rust
use rupamotion_image::{ConvertOptions, Effort, Format, Limits, convert_with};

fn to_small_webp(input: &[u8]) -> rupamotion_image::Result<Vec<u8>> {
    let options = ConvertOptions::default().with_quality(80).with_effort(Effort::Max);
    convert_with(input, Format::WebP, &options, &Limits::default())
}
```

The color profile is kept between PNG, JPEG and WebP. The other formats cannot store one, so it is dropped.

TGA has no signature, so it cannot be detected. Name it with `.with_from(Format::Tga)`.

## Work with pixels

Decode and encode in two steps to read or change the pixels in between:

```rust
use rupamotion_image::{EncodeOptions, Format, Limits, decode, encode_with};

fn to_webp(input: &[u8]) -> rupamotion_image::Result<Vec<u8>> {
    let image = decode(input, &Limits::default())?;
    println!("{} x {}", image.width(), image.height());

    let options = EncodeOptions::default().with_quality(80); // lossless without it
    encode_with(&image, Format::WebP, &options)
}
```

`Image` holds the pixels and the color profile, if the file has one. For TGA, use `decode_as(input, Format::Tga, &limits)`. To get only the width and height, `dimensions` reads the header without decoding.

## Limits for untrusted files

A tiny file can claim to hold an enormous image. `Limits` stops that before memory is allocated. The defaults allow 65 535 pixels per side, 2²⁸ pixels (about 268 million) in total and 1 GiB per buffer. For images from strangers, set them lower:

```rust
use rupamotion_image::Limits;

fn strict() -> Limits {
    let mut limits = Limits::default();
    limits.max_pixels = 50_000_000;
    limits
}
```

An image beyond a limit gives `Error::LimitExceeded`. Damaged files give an error too; the library is written never to panic on bad input.

## Only the formats you need

Each group of formats is a Cargo feature, and all are on by default:

| Feature | Formats               |
| ------- | --------------------- |
| `png`   | PNG                   |
| `jpeg`  | JPEG                  |
| `webp`  | WebP                  |
| `basic` | BMP, QOI, Netpbm, TGA |

```toml
[dependencies]
rupamotion-image = { version = "0.1", default-features = false, features = ["png"] }
```

The full API is on [docs.rs](https://docs.rs/rupamotion-image).
