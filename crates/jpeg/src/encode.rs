//! JPEG encoding from pixels: color transform, chroma subsampling, DCT and
//! quantization. The blocks are computed from the pixels again for each
//! quantization pass, as keeping their coefficients would take several times
//! the memory of the image.

use std::borrow::Cow;

use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat, Result, exif, icc};

use crate::dct::{Dct, ZIGZAG};
use crate::entropy::count;
use crate::frame::{Frame, FrameComponent};
use crate::markers::{Metadata, write_exif, write_icc, write_segment};
use crate::quant;
use crate::trellis::{self, Rates};

/// JPEG encoding settings.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Keep Exif, XMP, comments, other application data and what follows the
    /// image when optimizing. The color profile is always kept.
    pub keep_metadata: bool,
}

impl Options {
    /// Options with the given quality, at the default effort.
    #[must_use]
    pub const fn with_quality(quality: u8) -> Self {
        Self { quality, effort: Effort::Default, keep_metadata: false }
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
/// The image's color profile is written if it describes RGB samples, or gray
/// ones and the image is gray. An image with an RGB profile is stored as
/// color even if every pixel is gray, as the profile fits nothing else.
///
/// # Errors
///
/// [`Error::Unrepresentable`] for images wider or taller than 65 535
/// pixels or color profiles over 16 MB, or [`Error::OutOfMemory`].
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    encode_with(image, options, &Metadata::default())
}

/// Encodes at an internal quality, bypassing the quality map (calibration).
#[cfg(test)]
pub(crate) fn encode_internal(image: &Image, quality: u8) -> Result<Vec<u8>> {
    encode_tables(
        image,
        &Options::with_quality(quality),
        &Metadata::default(),
        quant::raw_tables(quality),
    )
}

/// Encodes with the image's color profile and the metadata of `metadata`.
pub(crate) fn encode_with(
    image: &Image,
    options: &Options,
    metadata: &Metadata,
) -> Result<Vec<u8>> {
    encode_tables(image, options, metadata, quant::tables(options.quality))
}

/// Encodes with the quantization tables `tables`.
fn encode_tables(
    image: &Image,
    options: &Options,
    metadata: &Metadata,
    tables: [[u16; 64]; 2],
) -> Result<Vec<u8>> {
    let width = u16::try_from(image.width()).map_err(|_| Error::Unrepresentable {
        reason: "JPEG images are at most 65 535 pixels wide",
    })?;
    let height = u16::try_from(image.height()).map_err(|_| Error::Unrepresentable {
        reason: "JPEG images are at most 65 535 pixels high",
    })?;
    let source = Source::new(image)?;
    let mut header = vec![0xFF, 0xD8];
    // JFIF: version 1.01, the density (without one, 1:1 pixels), no thumbnail.
    let (unit, [x0, x1], [y0, y1]) = metadata.density.unwrap_or((0, [0, 1], [0, 1]));
    let jfif = [b"JFIF\0\x01\x01".as_slice(), &[unit, x0, x1, y0, y1, 0, 0]].concat();
    write_segment(&mut header, 0xE0, &jfif)?;
    if let Some(tiff) = &metadata.exif {
        // The pixels are upright already.
        write_exif(&mut header, &exif::upright(tiff))?;
    }
    if let Some(profile) = image.color_profile()
        && let Some(profile) = icc::matching(profile, source.gray)?
    {
        write_icc(&mut header, &profile)?;
    }
    for (marker, payload) in &metadata.other {
        write_segment(&mut header, *marker, payload)?;
    }
    let frame = source.frame((width, height), &tables, options.effort)?;
    drop(source);
    smallest(&frame, &header, options.effort)
}

/// The smallest file of `frame`: sequential, and above `Fast` effort also
/// both progressive scripts.
pub(crate) fn smallest(frame: &Frame, header: &[u8], effort: Effort) -> Result<Vec<u8>> {
    let mut best = frame.sequential(header)?;
    if effort != Effort::Fast {
        let [ijg, spectral] = frame.scripts();
        for script in [ijg, spectral, frame.searched_script()?] {
            let candidate = frame.progressive(header, &script)?;
            if candidate.len() < best.len() {
                best = candidate;
            }
        }
    }
    Ok(best)
}

/// An image to encode: 8-bit pixels, stored as one gray component or as
/// Y, Cb and Cr with Cb and Cr at half resolution.
struct Source<'a> {
    image: Cow<'a, Image>,
    width: usize,
    height: usize,
    gray: bool,
}

/// The samples (minus 128) of one component for one row of MCUs, eight rows
/// for each block down, padded to whole MCUs.
struct Strip {
    samples: Vec<f32>,
    across: usize,
}

impl Strip {
    fn new(blocks_across: usize, blocks_down: usize) -> Result<Self> {
        let across = blocks_across * 8;
        Ok(Self { samples: try_filled(across * blocks_down * 8, 0.0)?, across })
    }

    /// Fills row `y` from `samples`; past the edge, the last one repeats.
    fn set(&mut self, y: usize, samples: impl Iterator<Item = f32>) {
        let mut last = 0.0;
        let mut samples = samples.fuse();
        for slot in self.samples.iter_mut().skip(y * self.across).take(self.across) {
            last = samples.next().unwrap_or(last);
            *slot = last;
        }
    }

    /// Fills row `y` with the row before it.
    fn repeat(&mut self, y: usize) {
        if let Some((before, rest)) = self.samples.split_at_mut_checked(y * self.across)
            && let Some(previous) = before.len().checked_sub(self.across)
        {
            for (slot, &sample) in rest.iter_mut().zip(before.iter().skip(previous)) {
                *slot = sample;
            }
        }
    }

    /// The samples of the block at (`bx`, `by`).
    fn block(&self, bx: usize, by: usize) -> [f32; 64] {
        let mut block = [0.0; 64];
        for (y, row) in block.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let start = (by * 8 + y) * self.across + bx * 8;
            if let Some(samples) = self.samples.get(start..).and_then(<[f32]>::first_chunk::<8>) {
                *row = *samples;
            }
        }
        block
    }
}

impl<'a> Source<'a> {
    fn new(image: &'a Image) -> Result<Self> {
        let eight_bit = match image.pixel_format() {
            PixelFormat::Gray16 => Some(PixelFormat::Gray8),
            PixelFormat::GrayAlpha16 => Some(PixelFormat::GrayAlpha8),
            PixelFormat::Rgb16 | PixelFormat::RgbF32 => Some(PixelFormat::Rgb8),
            PixelFormat::Rgba16 | PixelFormat::RgbaF32 => Some(PixelFormat::Rgba8),
            _ => None,
        };
        let image = match eight_bit {
            Some(format) => Cow::Owned(image.to_pixel_format(format, &Limits::UNLIMITED)?),
            None => Cow::Borrowed(image),
        };
        let mut source = Self {
            width: usize::try_from(image.width()).unwrap_or(0),
            height: usize::try_from(image.height()).unwrap_or(0),
            image,
            gray: false,
        };
        // An RGB profile cannot be stored with one component.
        if source.image.profile_space() != Some(icc::ProfileSpace::Rgb) {
            source.gray = source.all_gray()?;
        }
        Ok(source)
    }

    fn all_gray(&self) -> Result<bool> {
        if self.image.pixel_format().channels() <= 2 {
            return Ok(true);
        }
        let mut row = try_filled(self.width, [0; 3])?;
        Ok((0..self.height).all(|y| {
            self.row(y, &mut row);
            row.iter().all(|&[r, g, b]| r == g && g == b)
        }))
    }

    /// The pixels of row `y`, blended over white, as JPEG has no alpha.
    fn row(&self, y: usize, out: &mut [[u8; 3]]) {
        fn blend<const N: usize>(
            row: &[u8],
            out: &mut [[u8; 3]],
            rgba: impl Fn(&[u8; N]) -> [u8; 4],
        ) {
            for (slot, pixel) in out.iter_mut().zip(row.as_chunks::<N>().0) {
                let [r, g, b, a] = rgba(pixel);
                *slot = if a == u8::MAX {
                    [r, g, b]
                } else {
                    let a = u16::from(a);
                    [r, g, b].map(|c| {
                        let mixed = (u16::from(c) * a + 255 * (255 - a) + 127) / 255;
                        u8::try_from(mixed).unwrap_or(u8::MAX)
                    })
                };
            }
        }
        let format = self.image.pixel_format();
        let length = self.width * usize::from(format.bytes_per_pixel());
        let row = self.image.data().get(y * length..).unwrap_or_default();
        match format {
            PixelFormat::Gray8 => blend(row, out, |&[v]| [v, v, v, u8::MAX]),
            PixelFormat::GrayAlpha8 => blend(row, out, |&[v, a]| [v, v, v, a]),
            PixelFormat::Rgb8 => blend(row, out, |&[r, g, b]| [r, g, b, u8::MAX]),
            // The deeper formats were converted.
            _ => blend(row, out, |&pixel| pixel),
        }
    }

    /// The frame of this image with its quantized blocks: components 1, 2, 3
    /// (gray, or Y, Cb, Cr), the chroma ones with the second tables.
    fn frame(
        &self,
        (width, height): (u16, u16),
        tables: &[[u16; 64]; 2],
        effort: Effort,
    ) -> Result<Frame> {
        let half = (self.width.div_ceil(2), self.height.div_ceil(2));
        let (count, side) = if self.gray { (1, 8) } else { (3, 16) };
        let (mcus_across, mcus_down) = (self.width.div_ceil(side), self.height.div_ceil(side));
        let mut components = Vec::new();
        for id in 1..=count {
            let chroma = id > 1;
            let (w, h) = if chroma { half } else { (self.width, self.height) };
            let sampling = if self.gray || chroma { (1, 1) } else { (2, 2) };
            let (blocks_across, blocks_down) = (mcus_across * sampling.0, mcus_down * sampling.1);
            components.push(FrameComponent {
                id,
                sampling,
                quantization: u8::from(chroma),
                table: usize::from(chroma),
                blocks: try_filled(blocks_across * blocks_down, [0; 64])?,
                blocks_across,
                blocks_down,
                data_across: w.div_ceil(8),
                data_down: h.div_ceil(8),
            });
        }
        let quantization =
            (0_u8..).zip(tables.iter().copied()).take(components.len().min(2)).collect();
        let mut frame = Frame { width, height, components, quantization };
        self.quantize(&mut frame, tables, effort)?;
        Ok(frame)
    }

    /// Quantizes every block: rounded at `Fast` effort, otherwise chosen by
    /// the trellis, twice, each time with the symbol statistics of the blocks
    /// before.
    fn quantize(&self, frame: &mut Frame, tables: &[[u16; 64]; 2], effort: Effort) -> Result<()> {
        self.transform(frame, |c, chroma, block| *block = round(c, pick(tables, chroma)))?;
        if effort == Effort::Fast {
            return Ok(());
        }
        let order = frame.scan_order()?;
        for _ in 0..TRELLIS_PASSES {
            // AC statistics per table, as the scan codes them.
            let mut freqs = [[[0_u32; 256]; 2]; 2];
            frame.visit(&order, |component, block, last| {
                let [luma, chroma] = &mut freqs;
                let [dc, ac] = if component.table == 1 { chroma } else { luma };
                count(block, last, dc, ac);
            });
            let rates = [Rates::from_counts(&freqs[0][1]), Rates::from_counts(&freqs[1][1])];
            self.transform(frame, |c, chroma, block| {
                trellis::quantize(
                    c,
                    pick(tables, chroma),
                    pick(&rates, chroma),
                    TRELLIS_LAMBDA,
                    block,
                );
            })?;
        }
        Ok(())
    }

    /// Calls `f` with the DCT coefficients (in natural order) of each block,
    /// whether it is chroma, and the frame's block to fill.
    fn transform(
        &self,
        frame: &mut Frame,
        mut f: impl FnMut(&[f32; 64], bool, &mut [i16; 64]),
    ) -> Result<()> {
        let dct = Dct::new();
        let mut strips = Vec::new();
        for component in &frame.components {
            strips.push(Strip::new(component.blocks_across, component.sampling.1)?);
        }
        let mut rows = [try_filled(self.width, [0; 3])?, try_filled(self.width, [0; 3])?];
        let mcus_down = frame.components.first().map_or(0, |c| c.blocks_down / c.sampling.1);
        for my in 0..mcus_down {
            match strips.as_mut_slice() {
                [luma, cb, cr] => self.fill_color(my, &mut rows, [luma, cb, cr]),
                [gray] => self.fill_gray(my, &mut rows[0], gray),
                _ => {}
            }
            for (component, strip) in frame.components.iter_mut().zip(&strips) {
                let (across, v) = (component.blocks_across, component.sampling.1);
                let blocks = component.blocks.iter_mut().skip(my * v * across).take(v * across);
                for (i, block) in blocks.enumerate() {
                    let samples = strip.block(i % across, i / across);
                    f(&dct.forward(&samples), component.table == 1, block);
                }
            }
        }
        Ok(())
    }

    fn fill_gray(&self, my: usize, row: &mut [[u8; 3]], gray: &mut Strip) {
        for y in 0..8 {
            if my * 8 + y < self.height {
                self.row(my * 8 + y, row);
                gray.set(y, row.iter().map(|&[v, _, _]| f32::from(v) - 128.0));
            } else {
                gray.repeat(y);
            }
        }
    }

    /// JFIF YCbCr (ITU-R BT.601, full range), each chroma sample the mean of
    /// two by two pixels.
    fn fill_color(&self, my: usize, rows: &mut [Vec<[u8; 3]>; 2], [luma, cb, cr]: [&mut Strip; 3]) {
        for y in 0..8 {
            let top = (my * 8 + y) * 2;
            if top >= self.height {
                for strip_row in [y * 2, y * 2 + 1] {
                    luma.repeat(strip_row);
                }
                cb.repeat(y);
                cr.repeat(y);
                continue;
            }
            let [upper, lower] = rows;
            self.row(top, upper);
            self.row((top + 1).min(self.height - 1), lower);
            for (strip_row, row) in [(y * 2, &*upper), (y * 2 + 1, &*lower)] {
                luma.set(
                    strip_row,
                    row.iter().map(|&pixel| {
                        let [r, g, b] = pixel.map(f32::from);
                        0.299 * r + 0.587 * g + 0.114 * b - 128.0
                    }),
                );
            }
            cb.set(y, halved(upper, lower, |[r, g, b]| -0.168_736 * r - 0.331_264 * g + 0.5 * b));
            cr.set(y, halved(upper, lower, |[r, g, b]| 0.5 * r - 0.418_688 * g - 0.081_312 * b));
        }
    }
}

/// One row of a component at half resolution from two rows of pixels.
fn halved<'a>(
    upper: &'a [[u8; 3]],
    lower: &'a [[u8; 3]],
    sample: impl Fn([f32; 3]) -> f32 + 'a,
) -> impl Iterator<Item = f32> + 'a {
    // At an odd width the last column repeats.
    let pair = |pixels: &[[u8; 3]]| match *pixels {
        [left, right] => [left, right],
        [left, ..] => [left, left],
        [] => [[0; 3]; 2],
    };
    upper.chunks(2).zip(lower.chunks(2)).map(move |(upper, lower)| {
        let pixels = [pair(upper), pair(lower)];
        pixels.iter().flatten().fold(0.0, |sum, pixel| sum + sample(pixel.map(f32::from))) / 4.0
    })
}

/// `len` copies of `value`, or [`Error::OutOfMemory`].
fn try_filled<T: Clone>(len: usize, value: T) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)?;
    out.resize(len, value);
    Ok(out)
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

/// Trellis passes: the second uses the statistics of the first's choices.
const TRELLIS_PASSES: usize = 2;

/// The trellis's rate weight, in squared quantization steps per bit: tuned
/// with the tables (see `quant.rs`).
const TRELLIS_LAMBDA: f32 = 0.055;

/// The luminance or chrominance entry of a pair.
const fn pick<T>(pair: &[T; 2], chroma: bool) -> &T {
    let [luma, chroma_entry] = pair;
    if chroma { chroma_entry } else { luma }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::unwrap_used, reason = "test data")]
mod tests {
    use super::Source;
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
            let tables = quant::tables(quality);
            let source = Source::new(&image).unwrap();
            let frame = source.frame((w as u16, h as u16), &tables, Effort::Default).unwrap();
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
                visible(&read.components)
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
