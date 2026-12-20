//! Baseline JPEG encoding with Huffman tables made for each image.

use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat, Result};

use crate::dct::{Dct, ZIGZAG};
use crate::entropy::count;
use crate::frame::{Frame, FrameComponent};
use crate::markers::{Metadata, upright_exif, write_exif, write_icc, write_segment};
use crate::quant;
use crate::trellis::{self, Rates};

/// JPEG encoding settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Options {
    /// Quality from 1 to 100 (0 counts as 1): each number gives about the
    /// visual quality (mean SSIM on photographs) mozjpeg gives at the same
    /// number, in a smaller file. 80 looks the same as the original to most
    /// people at a fraction of the size.
    pub quality: u8,
    /// How hard to search for a small file: `Fast` writes a baseline file;
    /// higher efforts also try progressive scans and keep the smallest.
    pub effort: Effort,
}

impl Options {
    /// Options with the given quality, at the default effort.
    #[must_use]
    pub const fn with_quality(quality: u8) -> Self {
        Self { quality, effort: Effort::Default }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::with_quality(DEFAULT_QUALITY)
    }
}

/// Quality when none is given.
pub const DEFAULT_QUALITY: u8 = 80;

/// Encodes an image as a JPEG, with trellis quantization and progressive
/// scans where they are smaller. Gray images are stored with one
/// component; color is stored as YCbCr with chroma at half resolution in both
/// directions (4:2:0). JPEG has no transparency: transparent pixels are shown
/// over white. Samples deeper than 8 bits are rounded to 8.
///
/// # Errors
///
/// [`Error::Unrepresentable`] for images wider or taller than 65 535
/// pixels, or [`Error::OutOfMemory`].
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    encode_with(image, *options, &Metadata::default())
}

/// Encodes at an internal quality, bypassing the quality map (calibration).
#[cfg(test)]
pub(crate) fn encode_internal(image: &Image, quality: u8) -> Result<Vec<u8>> {
    encode_tables(
        image,
        Options::with_quality(quality),
        &Metadata::default(),
        quant::raw_tables(quality),
    )
}

/// Encodes with the color profile and, if present, the metadata of `metadata`.
pub(crate) fn encode_with(image: &Image, options: Options, metadata: &Metadata) -> Result<Vec<u8>> {
    encode_tables(image, options, metadata, quant::tables(options.quality))
}

/// Encodes with the quantization tables `tables`.
fn encode_tables(
    image: &Image,
    options: Options,
    metadata: &Metadata,
    tables: [[u16; 64]; 2],
) -> Result<Vec<u8>> {
    let width = u16::try_from(image.width()).map_err(|_| Error::Unrepresentable {
        reason: "JPEG images are at most 65 535 pixels wide",
    })?;
    let height = u16::try_from(image.height()).map_err(|_| Error::Unrepresentable {
        reason: "JPEG images are at most 65 535 pixels high",
    })?;
    let planes = planes(image)?;
    let dct = Dct::new();
    let coefficients: Vec<Vec<[f32; 64]>> =
        planes.iter().map(|plane| plane.coefficients(&dct)).collect();
    let order = scan_order(&planes);
    let blocks = quantize(&planes, &coefficients, &tables, &order, options.effort);

    let mut header = Vec::new();
    header.extend_from_slice(&[0xFF, 0xD8]);
    // JFIF: version 1.01, no density unit, 1:1 aspect, no thumbnail.
    write_segment(&mut header, 0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0")?;
    if let Some(exif) = &metadata.exif {
        // The pixels are upright already.
        write_exif(&mut header, &upright_exif(exif))?;
    }
    if let Some(icc) = &metadata.icc {
        write_icc(&mut header, icc)?;
    }
    for (marker, payload) in &metadata.other {
        write_segment(&mut header, *marker, payload)?;
    }
    let frame = frame(width, height, planes, blocks, &tables);
    smallest(&frame, &header, options.effort)
}

/// The frame of `planes` with their quantized `blocks`: components 1, 2, 3
/// (gray, or Y, Cb, Cr), the chroma ones with the second tables.
fn frame(
    width: u16,
    height: u16,
    planes: Vec<Plane>,
    blocks: Vec<Vec<[i16; 64]>>,
    tables: &[[u16; 64]; 2],
) -> Frame {
    let quantization: Vec<(u8, [u16; 64])> =
        (0_u8..).zip(tables.iter().copied()).take(planes.len().min(2)).collect();
    let components = (1_u8..)
        .zip(planes.into_iter().zip(blocks))
        .map(|(id, (plane, blocks))| FrameComponent {
            id,
            sampling: plane.sampling,
            quantization: u8::from(plane.chroma),
            table: usize::from(plane.chroma),
            blocks,
            blocks_across: plane.blocks_across,
            blocks_down: plane.blocks_down,
            data_across: plane.width.div_ceil(8),
            data_down: plane.height.div_ceil(8),
        })
        .collect();
    Frame { width, height, components, quantization }
}

/// The smallest file of `frame`: sequential, and above `Fast` effort also
/// both progressive scripts.
pub(crate) fn smallest(frame: &Frame, header: &[u8], effort: Effort) -> Result<Vec<u8>> {
    let mut best = frame.sequential(header)?;
    if effort != Effort::Fast {
        let [ijg, spectral] = frame.scripts();
        for script in [ijg, spectral, frame.searched_script()] {
            let candidate = frame.progressive(header, &script)?;
            if candidate.len() < best.len() {
                best = candidate;
            }
        }
    }
    Ok(best)
}

/// One color component: its samples (minus 128) at its own resolution, and
/// how many of its samples go in each direction of an MCU.
struct Plane {
    samples: Vec<f32>,
    width: usize,
    height: usize,
    /// Blocks per MCU across and down (the sampling factors).
    sampling: (usize, usize),
    /// Blocks across and down, padded to whole MCUs.
    blocks_across: usize,
    blocks_down: usize,
    chroma: bool,
}

impl Plane {
    /// The component's DCT coefficients in natural order, block by block,
    /// row by row.
    fn coefficients(&self, dct: &Dct) -> Vec<[f32; 64]> {
        let mut blocks = Vec::with_capacity(self.blocks_across.saturating_mul(self.blocks_down));
        for by in 0..self.blocks_down {
            for bx in 0..self.blocks_across {
                let mut block = [0.0_f32; 64];
                for (i, sample) in block.iter_mut().enumerate() {
                    // Past the edge, the last row or column repeats.
                    let x = (bx * 8 + i % 8).min(self.width.saturating_sub(1));
                    let y = (by * 8 + i / 8).min(self.height.saturating_sub(1));
                    *sample = self.samples.get(y * self.width + x).copied().unwrap_or(0.0);
                }
                blocks.push(dct.forward(&block));
            }
        }
        blocks
    }
}

/// Coefficients rounded to the nearest step of `table`, in zigzag order.
fn round(coefficients: &[f32; 64], table: &[u16; 64]) -> [i16; 64] {
    let mut quantized = [0_i16; 64];
    for (slot, &natural) in quantized.iter_mut().zip(&ZIGZAG) {
        let q = f32::from(table.get(natural).copied().unwrap_or(1));
        let value = coefficients.get(natural).copied().unwrap_or(0.0) / q;
        // DC differences must fit 11 bits and AC values 10 (8-bit baseline).
        let limit = if natural == 0 { 2047.0 } else { 1023.0 };
        #[allow(clippy::cast_possible_truncation, reason = "clamped to ±2047")]
        let rounded = value.round().clamp(-limit, limit) as i16;
        *slot = rounded;
    }
    quantized
}

/// Quantized blocks of every plane: rounded at `Fast` effort, otherwise
/// chosen by the trellis, twice, each time with the symbol statistics of the
/// blocks before.
fn quantize(
    planes: &[Plane],
    coefficients: &[Vec<[f32; 64]>],
    tables: &[[u16; 64]; 2],
    order: &[(usize, usize)],
    effort: Effort,
) -> Vec<Vec<[i16; 64]>> {
    let mut blocks: Vec<Vec<[i16; 64]>> = planes
        .iter()
        .zip(coefficients)
        .map(|(plane, c)| c.iter().map(|b| round(b, pick(tables, plane.chroma))).collect())
        .collect();
    if effort == Effort::Fast {
        return blocks;
    }
    let lambda = TRELLIS_LAMBDA;
    for _ in 0..TRELLIS_PASSES {
        // AC statistics per table, as the scan codes them.
        let mut freqs = [[[0_u32; 256]; 2]; 2];
        let mut previous = vec![0_i16; planes.len()];
        for &(component, at) in order {
            let (Some(plane), Some(block), Some(last)) = (
                planes.get(component),
                blocks.get(component).and_then(|b| b.get(at)),
                previous.get_mut(component),
            ) else {
                continue;
            };
            let [luma, chroma] = &mut freqs;
            let [dc, ac] = if plane.chroma { chroma } else { luma };
            count(block, *last, dc, ac);
            *last = block[0];
        }
        let rates = [Rates::from_counts(&freqs[0][1]), Rates::from_counts(&freqs[1][1])];
        for ((plane, coefficients), blocks) in planes.iter().zip(coefficients).zip(&mut blocks) {
            let table = pick(tables, plane.chroma);
            let rates = pick(&rates, plane.chroma);
            for (c, block) in coefficients.iter().zip(blocks.iter_mut()) {
                trellis::quantize(c, table, rates, lambda, block);
            }
        }
    }
    blocks
}

/// Trellis passes: the second uses the statistics of the first's choices.
const TRELLIS_PASSES: usize = 2;

/// The trellis's rate weight, in squared quantization steps per bit: tuned
/// with the tables (see `quant.rs`).
const TRELLIS_LAMBDA: f32 = 0.055;

/// The image as color components ready for the transform: one gray
/// component, or Y, Cb and Cr with Cb and Cr at half resolution.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "positions are below width × height, which the image's limits bound"
)]
fn planes(image: &Image) -> Result<Vec<Plane>> {
    let rgba = image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?;
    let width = usize::try_from(image.width()).unwrap_or(0);
    let height = usize::try_from(image.height()).unwrap_or(0);
    // JPEG has no alpha: blend over white.
    let blended: Vec<[u8; 3]> = rgba
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            let a = u16::from(a);
            [r, g, b].map(|c| {
                let mixed = (u16::from(c) * a + 255 * (255 - a) + 127) / 255;
                u8::try_from(mixed).unwrap_or(u8::MAX)
            })
        })
        .collect();
    let gray = blended.iter().all(|&[r, g, b]| r == g && g == b);
    let pixels: Vec<[f32; 3]> = blended.iter().map(|p| p.map(f32::from)).collect();
    if gray {
        let samples = pixels.iter().map(|&[v, _, _]| v - 128.0).collect();
        return Ok(vec![Plane {
            samples,
            width,
            height,
            sampling: (1, 1),
            blocks_across: width.div_ceil(8),
            blocks_down: height.div_ceil(8),
            chroma: false,
        }]);
    }
    // JFIF YCbCr (ITU-R BT.601, full range).
    let mut y = Vec::with_capacity(pixels.len());
    let mut cb = Vec::with_capacity(pixels.len());
    let mut cr = Vec::with_capacity(pixels.len());
    for &[r, g, b] in &pixels {
        y.push(0.299 * r + 0.587 * g + 0.114 * b - 128.0);
        cb.push(-0.168_736 * r - 0.331_264 * g + 0.5 * b);
        cr.push(0.5 * r - 0.418_688 * g - 0.081_312 * b);
    }
    let (mcus_across, mcus_down) = (width.div_ceil(16), height.div_ceil(16));
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let half = |full: &[f32]| -> Vec<f32> {
        let mut out = Vec::with_capacity(chroma_width * chroma_height);
        for cy in 0..chroma_height {
            for cx in 0..chroma_width {
                let mut sum = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let x = (cx * 2 + dx).min(width - 1);
                    let yy = (cy * 2 + dy).min(height - 1);
                    sum += full.get(yy * width + x).copied().unwrap_or(0.0);
                }
                out.push(sum / 4.0);
            }
        }
        out
    };
    let chroma = |samples| Plane {
        samples,
        width: chroma_width,
        height: chroma_height,
        sampling: (1, 1),
        blocks_across: mcus_across,
        blocks_down: mcus_down,
        chroma: true,
    };
    Ok(vec![
        Plane {
            samples: y,
            width,
            height,
            sampling: (2, 2),
            blocks_across: mcus_across * 2,
            blocks_down: mcus_down * 2,
            chroma: false,
        },
        chroma(half(&cb)),
        chroma(half(&cr)),
    ])
}

/// The order blocks are coded in one scan of all components, as (component,
/// block index): MCU by MCU, each component's blocks of the MCU in raster
/// order. A single component is coded block by block.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "block positions are below the padded block counts"
)]
fn scan_order(planes: &[Plane]) -> Vec<(usize, usize)> {
    let (mcus_across, mcus_down) = match planes.first() {
        Some(p) => (p.blocks_across / p.sampling.0, p.blocks_down / p.sampling.1),
        None => (0, 0),
    };
    let mut order = Vec::new();
    for my in 0..mcus_down {
        for mx in 0..mcus_across {
            for (component, plane) in planes.iter().enumerate() {
                let (h, v) = plane.sampling;
                for dy in 0..v {
                    for dx in 0..h {
                        order.push((component, (my * v + dy) * plane.blocks_across + mx * h + dx));
                    }
                }
            }
        }
    }
    order
}

/// The luminance or chrominance entry of a pair.
const fn pick<T>(pair: &[T; 2], chroma: bool) -> &T {
    let [luma, chroma_entry] = pair;
    if chroma { chroma_entry } else { luma }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::unwrap_used, reason = "test data")]
mod tests {
    use super::{Dct, frame, planes, quantize, scan_order};
    use crate::decode::decode;
    use crate::quant;
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat};

    #[test]
    fn progressive_scripts_decode_to_the_sequential_pixels() {
        for (format, w, h, quality) in [
            (PixelFormat::Rgb8, 37, 23, 75),
            (PixelFormat::Rgb8, 129, 67, 95),
            (PixelFormat::Gray8, 41, 9, 60),
            (PixelFormat::Rgb8, 8, 8, 30),
        ] {
            let channels = usize::from(format.bytes_per_pixel());
            let mut seed = 99_u32;
            let data: Vec<u8> = (0..(w * h) as usize * channels)
                .map(|i| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    let x = (i / channels) % w as usize;
                    ((x * 3 + (i % channels) * 70) as u32 + (seed >> 28)) as u8
                })
                .collect();
            let image = Image::from_raw(w, h, format, data, &Limits::default()).unwrap();
            let planes = planes(&image).unwrap();
            let tables = quant::tables(quality);
            let coefficients: Vec<_> = planes.iter().map(|p| p.coefficients(&Dct::new())).collect();
            let order = scan_order(&planes);
            let blocks = quantize(&planes, &coefficients, &tables, &order, Effort::Default);
            let frame = frame(w as u16, h as u16, planes, blocks, &tables);
            let header = [0xFF, 0xD8];
            let sequential = frame.sequential(&header).unwrap();
            let reference = decode(&sequential, &Limits::default()).unwrap();
            // Blocks past the image data (MCU padding) keep only their DC: the
            // AC scans of a progressive file cover the image data alone.
            let visible = |components: &[crate::frame::FrameComponent]| -> Vec<Vec<[i16; 64]>> {
                components
                    .iter()
                    .map(|c| {
                        c.blocks
                            .iter()
                            .enumerate()
                            .map(|(i, b)| {
                                let (x, y) = (i % c.blocks_across, i / c.blocks_across);
                                let mut b = *b;
                                if x >= c.data_across || y >= c.data_down {
                                    b[1..].fill(0);
                                }
                                b
                            })
                            .collect()
                    })
                    .collect()
            };
            let blocks = |file: &[u8]| -> Vec<Vec<[i16; 64]>> {
                let read = crate::coefficients::read(file, &Limits::default()).unwrap();
                visible(&read.frame.components)
            };
            let written = visible(&frame.components);
            // Our own reader gives back exactly the coefficients written.
            assert_eq!(blocks(&sequential), written, "{format:?} {w}×{h} sequential");
            for (i, script) in frame.scripts().iter().enumerate() {
                let file = frame.progressive(&header, script).unwrap();
                let decoded = decode(&file, &Limits::default())
                    .unwrap_or_else(|e| panic!("{format:?} {w}×{h} script {i}: {e}"));
                assert_eq!(decoded, reference, "{format:?} {w}×{h} script {i}");
                assert_eq!(blocks(&file), written, "{format:?} {w}×{h} script {i} coefficients");
            }
        }
    }
}
