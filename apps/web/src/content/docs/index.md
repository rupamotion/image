---
name: Get started
title: Documentation | Rupamotion Image
description: Install Rupamotion Image and make your first image smaller, from the command line, in JavaScript or in Rust.
h1: Get started
lead: Make images smaller and convert them, on your own machine.
order: 1
---

Rupamotion Image comes in four forms. They share one Rust core, so they give the same results.

| You want to                         | Use                                               |
| ----------------------------------- | ------------------------------------------------- |
| Compress a few images right now     | The [web app](/image/), nothing to install        |
| Process folders or automate a build | The [command line](/image/docs/cli/)              |
| Handle images in a site or Node app | The [JavaScript library](/image/docs/javascript/) |
| Handle images in a Rust program     | The [Rust crate](/image/docs/rust/)               |

## Install the command line tool

With [Node](https://nodejs.org) 20 or newer:

```sh
npm install --global @rupamotion/image
rupa-image --version
```

Or with [Rust](https://rustup.rs) 1.100 or newer:

```sh
cargo install rupamotion-image-cli
```

To try it once without installing, put `npx @rupamotion/image` in place of `rupa-image` in any command.

The npm package has native programs for Windows, macOS and Linux, on x64 and arm64. Names and options can still change before version 1.0.

## Make your first file smaller

```sh
rupa-image optimize photo.png -d small
```

This writes a smaller `small/photo.png` with exactly the same pixels. Your original stays as it is.

For a much smaller file, allow a loss you are unlikely to notice:

```sh
rupa-image optimize photo.png --lossy -d smaller
```

## Lossless or lossy

- **Lossless** keeps every pixel. It is the default for `optimize`, and right for logos, screenshots and anything you will edit again.
- **Lossy** changes pixels slightly to save much more. It suits photos and images that are only shown on a page.

[Formats and quality](/image/docs/formats/) explains what each format does in either mode.

## Privacy

Images are read, processed and written on your machine. The tools make no network requests with your images, and there is no tracking.

The web app and this documentation use no analytics and no cookies. Hosting is described in the [Privacy Policy](https://rupamotion.com/privacy/) of rupamotion.com.

## Source and help

The code is open source under the MIT license, [on GitHub](https://github.com/rupamotion/image). Something not working, or an idea? [Open an issue](https://github.com/rupamotion/image/issues). How the encoders compare with other tools, and how to repeat the measurements, is in the [benchmarks](https://github.com/rupamotion/image/blob/main/benches/README.md).
