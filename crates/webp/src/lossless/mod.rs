//! The VP8L lossless encoder.
//!
//! Each candidate plan of transforms (a palette, or subtract green with
//! spatial prediction and cross-color) is carried through the whole
//! pipeline: transforms chosen per tile, a near-optimal parse with a color
//! cache, and meta prefix codes per tile. The smallest stream wins.
//!
//! Sizes are computed exactly from symbol statistics, so only streams that
//! are the smallest so far are written out, and each parse takes 32 bits per
//! step. Large images try their plans one after another, to hold the state
//! of one at a time.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "dimensions are at most 16384, so sizes and counts fit"
)]

mod cluster;
pub(crate) mod codes;
mod refs;
mod transform;

use std::sync::Mutex;

use rupamotion_image_core::{Effort, Result};

use crate::{alloc, parallel};
use cluster::Tiles;
use codes::{BitWriter, Meta, main_image_bits, write_main_image, write_sub_image};
use refs::{Parse, Parser};
use transform::{
    Palette, apply_multipliers, apply_predictors, choose_multipliers, choose_predictors,
    palette_deltas, subtract_green,
};

/// Largest width or height VP8L can store.
pub(crate) const MAX_SIDE: u32 = 16_384;
/// Images with more pixels try their plans one at a time.
const LARGE: usize = if cfg!(test) { 1 << 14 } else { 1 << 21 };
const ALL_MODES: [u8; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

/// What a candidate does to the pixels before coding them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Color indexing, with the palette's indexes coded as they are.
    Palette,
    /// Color indexing with the palette ordered so that touching colors get
    /// nearby indexes, then spatial prediction of the indexes with tiles of
    /// `1 << bits`: dithered and anti-aliased images.
    PalettePredict { bits: u8 },
    /// Spatial prediction with tiles of `1 << bits`, optionally after
    /// subtracting green, followed by cross-color.
    Predict { subtract_green: bool, bits: u8 },
    /// Green subtracted from red and blue, nothing else: flat graphics with
    /// colors that vary together.
    SubtractGreen,
    /// The pixels as they are.
    Plain,
}

/// The image to code and its palette, if it has few colors.
struct Source<'a> {
    argb: &'a [u32],
    width: usize,
    palette: Option<Palette>,
    /// The palette's order for [`Plan::PalettePredict`], when a plan asks for it.
    touch_order: Vec<usize>,
}

/// A plan's transforms applied: their bits, and a parser of the image left
/// to code.
struct Prepared {
    transforms: BitWriter,
    parser: Parser,
}

fn prepare(source: &Source<'_>, plan: Plan, effort: Effort) -> Result<Prepared> {
    let mut w = BitWriter::default();
    let mut width = source.width;
    let mut image;
    if let (Plan::Palette | Plan::PalettePredict { .. }, Some(palette)) = (plan, &source.palette) {
        let sorted = palette.sorted_order();
        let order = if plan == Plan::Palette { &sorted } else { &source.touch_order };
        let colors: Vec<u32> =
            order.iter().filter_map(|&k| palette.colors.get(k).copied()).collect();
        w.put(1, 1);
        w.put(3, 2);
        w.put(colors.len().saturating_sub(1) as u32, 8);
        write_sub_image(&mut w, colors.len(), &palette_deltas(&colors))?;
        (image, width) = palette.index_image(width, order)?;
        if let Plan::PalettePredict { bits } = plan {
            // Only green varies, so cross-color has nothing to do.
            predict(&mut w, &mut image, width, bits, false)?;
        }
    } else {
        image = alloc::copied(source.argb)?;
        if matches!(plan, Plan::SubtractGreen | Plan::Predict { subtract_green: true, .. }) {
            w.put(1, 1);
            w.put(2, 2);
            subtract_green(&mut image);
        }
        if let Plan::Predict { bits, .. } = plan {
            predict(&mut w, &mut image, width, bits, true)?;
        }
    }
    w.put(0, 1);
    Ok(Prepared { transforms: w, parser: Parser::new(image, width, effort)? })
}

/// A way to code a main image: a parse, its meta codes, and the exact size
/// in bits.
struct Coded {
    bits: usize,
    parse: Parse,
    meta: Option<Meta>,
}

/// `parse` coded with one group of codes, and with meta codes of tiles of
/// `1 << bits` pixels for each of `tile_bits` (ascending): the smallest.
fn code(parser: &Parser, parse: Parse, tile_bits: std::ops::Range<u8>) -> Result<Coded> {
    let coding = parser.coded_by(&parse);
    let width = coding.width;
    let single = main_image_bits(width, parse.cache_bits, None, &[coding.histogram()])?;
    let mut sizes: Vec<Tiles> = Vec::new();
    for bits in tile_bits {
        let next = match sizes.last() {
            None => Tiles::new(&coding, bits),
            Some(last) => last.doubled(parse.cache_bits),
        };
        sizes.push(next);
    }
    let found = parallel::map(&sizes, |tiles| -> Result<Option<(usize, Meta)>> {
        let mut best: Option<(usize, Meta)> = None;
        for (meta, histograms) in cluster::cluster(tiles, parse.cache_bits) {
            if histograms.len() > 1 {
                let bits = main_image_bits(width, parse.cache_bits, Some(&meta), &histograms)?;
                if best.as_ref().is_none_or(|b| bits < b.0) {
                    best = Some((bits, meta));
                }
            }
        }
        Ok(best)
    });
    let mut best = (single, None);
    for found in found {
        if let Some((bits, meta)) = found?
            && bits < best.0
        {
            best = (bits, Some(meta));
        }
    }
    Ok(Coded { bits: best.0, parse, meta: best.1 })
}

/// The tile sizes to try for `parse`, from the smallest the tile count
/// allows: small images get small tiles.
fn tile_sizes(parser: &Parser, parse: &Parse, effort: Effort) -> std::ops::Range<u8> {
    if parse.steps.len() <= 64 {
        return 0..0;
    }
    let smallest = cluster::tile_bits(parser.width(), parser.height(), 2);
    let tries = match effort {
        Effort::Fast => 1,
        Effort::Max => 5,
        _ => 3,
    };
    smallest..(smallest + tries).min(10)
}

/// Tries more for a plan worth it: further parses, and parses under the
/// costs of the meta codes found (twice, each from the last), keeping the
/// smallest main image.
fn refine(parser: &Parser, best: &mut Coded, effort: Effort) -> Result<()> {
    let try_parse = |parse: Parse| {
        let sizes = tile_sizes(parser, &parse, effort);
        code(parser, parse, sizes)
    };
    let from_runs = parser.reparse_runs(&best.parse)?;
    let without_cache = parser.without_cache(from_runs.as_ref().unwrap_or(&best.parse))?;
    for parse in [from_runs, without_cache].into_iter().flatten() {
        let coded = try_parse(parse)?;
        if coded.bits < best.bits {
            *best = coded;
        }
    }
    let Some(meta) = &best.meta else {
        return Ok(());
    };
    let tile_bits = meta.bits;
    let mut last: Option<Coded> = None;
    for _ in 0..2 {
        let from = last.as_ref().unwrap_or(best);
        let Some(meta) = &from.meta else {
            break;
        };
        let Some(parse) = parser.reparse(&from.parse, meta)? else {
            break;
        };
        let coded = code(parser, parse, tile_bits..tile_bits + 1)?;
        if coded.bits < best.bits {
            *best = coded;
            last = None;
        } else {
            last = Some(coded);
        }
    }
    Ok(())
}

/// Writes a predictor transform with tiles of `1 << bits` and applies it,
/// followed by cross-color if `cross_color` and it helps.
fn predict(
    w: &mut BitWriter,
    image: &mut [u32],
    width: usize,
    bits: u8,
    cross_color: bool,
) -> Result<()> {
    let modes = choose_predictors(image, width, bits, &ALL_MODES)?;
    w.put(1, 1);
    w.put(0, 2);
    w.put(u32::from(bits) - 2, 3);
    let pixels = alloc::collected(modes.iter().map(|&m| 0xff00_0000 | (u32::from(m) << 8)))?;
    write_sub_image(w, width.div_ceil(1 << bits), &pixels)?;
    apply_predictors(image, width, bits, &modes);
    if !cross_color {
        return Ok(());
    }
    let cc_bits = (bits + 1).min(9);
    let multipliers = choose_multipliers(image, width, cc_bits)?;
    if multipliers.iter().any(|m| *m != transform::Multipliers::default()) {
        w.put(1, 1);
        w.put(1, 2);
        w.put(u32::from(cc_bits) - 2, 3);
        let pixels = alloc::collected(multipliers.iter().map(|m| m.to_pixel()))?;
        write_sub_image(w, width.div_ceil(1 << cc_bits), &pixels)?;
        apply_multipliers(image, width, cc_bits, &multipliers);
    }
    Ok(())
}

/// The plans worth trying for an image of `colors` colors (`None` over 256)
/// at this effort.
fn plans(colors: Option<usize>, width: usize, height: usize, effort: Effort) -> Vec<Plan> {
    let mut plans = Vec::new();
    if let Some(colors) = colors {
        plans.push(Plan::Palette);
        // Indexes are predicted only unbundled: in a bundle, a pixel holds
        // the indexes of several.
        // Tiles a step smaller than for colors: an index is one channel, so
        // its modes are cheap.
        if colors > 16 && effort != Effort::Fast {
            let bits = cluster::tile_bits(width, height, 2).min(5);
            plans.push(Plan::PalettePredict { bits: bits.saturating_sub(1).max(2) });
            if effort == Effort::Max {
                plans.push(Plan::PalettePredict { bits });
            }
        }
    }
    // Predictor tiles as small as a bounded tile count allows (4×4 pixels
    // for small images), as libwebp chooses them at its slowest setting.
    let bits = cluster::tile_bits(width, height, 2).min(5);
    match effort {
        Effort::Fast => {
            if plans.is_empty() {
                plans.push(Plan::Predict { subtract_green: true, bits: bits.max(4) });
                plans.push(Plan::Plain);
            }
        }
        Effort::Max => {
            for bits in [bits.saturating_sub(1).max(2), bits, bits + 1] {
                plans.push(Plan::Predict { subtract_green: true, bits });
            }
            plans.push(Plan::Predict { subtract_green: false, bits });
            plans.push(Plan::SubtractGreen);
            plans.push(Plan::Plain);
        }
        _ => {
            // Prediction suits photographs; flat graphics and text compress
            // far better as they are, where copies find repeated shapes.
            plans.push(Plan::Predict { subtract_green: true, bits });
            plans.push(Plan::SubtractGreen);
            plans.push(Plan::Plain);
        }
    }
    plans.dedup();
    plans
}

/// A plan carried out at an effort.
struct Candidate {
    effort: Effort,
    prepared: Prepared,
    coded: Coded,
}

impl Candidate {
    fn new(source: &Source<'_>, plan: Plan, effort: Effort) -> Result<Self> {
        let prepared = prepare(source, plan, effort)?;
        let parse = prepared.parser.parse()?;
        let sizes = tile_sizes(&prepared.parser, &parse, effort);
        let coded = code(&prepared.parser, parse, sizes)?;
        Ok(Self { effort, prepared, coded })
    }

    /// Size of the stream.
    fn bits(&self) -> usize {
        self.prepared.transforms.bit_len() + self.coded.bits
    }

    fn is_worth_refining(&self, smallest: usize) -> bool {
        self.effort != Effort::Fast && self.bits() as u64 * 100 <= smallest as u64 * 110
    }

    fn refine(&mut self) -> Result<()> {
        refine(&self.prepared.parser, &mut self.coded, self.effort)
    }
}

/// The smallest stream over the plans tried so far.
struct Smallest<'a> {
    prefix: &'a [u8],
    bits: usize,
    stream: Vec<u8>,
}

impl Smallest<'_> {
    /// Writes a plan's stream if it is smaller.
    fn offer(&mut self, candidate: &Candidate) -> Result<()> {
        let Candidate { prepared, coded, .. } = candidate;
        let bits = candidate.bits();
        if bits >= self.bits {
            return Ok(());
        }
        // Freed first, so that two streams are never held.
        self.stream = Vec::new();
        self.bits = bits;
        let mut w = BitWriter::default();
        w.reserve(8 * self.prefix.len() + bits)?;
        for &byte in self.prefix {
            w.put(u32::from(byte), 8);
        }
        w.append(&prepared.transforms);
        write_main_image(&mut w, &prepared.parser.coded_by(&coded.parse), coded.meta.as_ref())?;
        debug_assert_eq!(w.bit_len(), 8 * self.prefix.len() + bits);
        self.stream = w.finish();
        Ok(())
    }
}

/// The smallest coded image stream over the candidate plans, after the bytes
/// of `prefix`. An effort also tries all that the lower ones do, so that it
/// never gives a larger stream. Every plan is coded once; past the fast
/// effort, those within 10 % of the smallest of their effort are then refined (a better parse
/// can overtake by that much).
///
/// # Errors
///
/// [`Error::OutOfMemory`](rupamotion_image_core::Error::OutOfMemory).
pub(crate) fn encode_stream(
    argb: &[u32],
    width: usize,
    effort: Effort,
    prefix: &[u8],
) -> Result<Vec<u8>> {
    let efforts: &[Effort] = match effort {
        Effort::Fast => &[Effort::Fast],
        Effort::Max => &[Effort::Fast, Effort::Default, Effort::Max],
        _ => &[Effort::Fast, Effort::Default],
    };
    let palette = Palette::of(argb)?;
    let colors = palette.as_ref().map(|p| p.colors.len());
    let jobs: Vec<(Effort, Plan)> = efforts
        .iter()
        .flat_map(|&e| plans(colors, width, argb.len() / width, e).into_iter().map(move |p| (e, p)))
        .collect();
    let touch_order = match &palette {
        Some(p) if jobs.iter().any(|(_, p)| matches!(p, Plan::PalettePredict { .. })) => {
            p.touch_order(width)
        }
        _ => Vec::new(),
    };
    let source = Source { argb, width, palette, touch_order };
    let mut best = Smallest { prefix, bits: usize::MAX, stream: Vec::new() };
    if argb.len() > LARGE {
        // The smallest so far of the current effort, as below.
        let (mut current, mut smallest) = (Effort::Fast, usize::MAX);
        for (effort, plan) in jobs {
            if effort != current {
                (current, smallest) = (effort, usize::MAX);
            }
            let mut candidate = Candidate::new(&source, plan, effort)?;
            smallest = smallest.min(candidate.bits());
            if candidate.is_worth_refining(smallest) {
                candidate.refine()?;
            }
            best.offer(&candidate)?;
        }
        return Ok(best.stream);
    }
    let firsts = parallel::map(&jobs, |&(effort, plan)| Candidate::new(&source, plan, effort));
    let firsts = firsts.into_iter().collect::<Result<Vec<_>>>()?;
    // Each effort refines what it would alone, so that it finds no less.
    let smallest = |effort: Effort| {
        firsts.iter().filter(|c| c.effort == effort).map(Candidate::bits).min().unwrap_or(0)
    };
    let limits: Vec<usize> = firsts.iter().map(|c| smallest(c.effort)).collect();
    let least = limits.iter().copied().min().unwrap_or(0);
    let cells: Vec<_> = firsts.into_iter().zip(limits).map(|c| Mutex::new(Some(c))).collect();
    let refined = parallel::map(&cells, |cell| -> Result<Option<Candidate>> {
        let taken = cell.lock().ok().and_then(|mut cell| cell.take());
        let Some((mut candidate, limit)) = taken else {
            return Ok(None);
        };
        if candidate.is_worth_refining(limit) {
            candidate.refine()?;
        } else if candidate.bits() > least {
            // Only the smallest matters among those not refined.
            return Ok(None);
        }
        Ok(Some(candidate))
    });
    for candidate in refined {
        if let Some(candidate) = candidate? {
            best.offer(&candidate)?;
        }
    }
    Ok(best.stream)
}

/// Encodes ARGB pixels as a `VP8L` chunk payload. Sides are at most
/// [`MAX_SIDE`].
///
/// # Errors
///
/// [`Error::OutOfMemory`](rupamotion_image_core::Error::OutOfMemory).
pub(crate) fn encode(argb: &[u32], width: u32, height: u32, effort: Effort) -> Result<Vec<u8>> {
    let mut w = BitWriter::default();
    w.put(0x2f, 8);
    w.put(width - 1, 14);
    w.put(height - 1, 14);
    w.put(u32::from(argb.iter().any(|&p| p >> 24 != 0xff)), 1);
    w.put(0, 3);
    encode_stream(argb, width as usize, effort, &w.finish())
}

#[cfg(test)]
mod tests {
    use super::{LARGE, encode};
    use crate::tests::noise;
    use rupamotion_image_core::Effort;

    #[test]
    fn a_higher_effort_is_never_larger() {
        // Small tiles cost thin images more than they save.
        for (width, height) in [(4096, 1), (1, 4096), (1024, 4), (4, 1024), (300, 7), (16, 16)] {
            let argb: Vec<u32> = noise(width * height, 11)
                .zip(0..)
                .map(|(n, i)| {
                    let (x, y) = (i % width, i / width);
                    let channel = |c: u32| ((x * 3 + y * 2) / (7 + c) + (n >> (8 * c)) % 11) & 0xff;
                    0xff00_0000 | channel(2) << 16 | channel(1) << 8 | channel(0)
                })
                .collect();
            let sizes = [Effort::Fast, Effort::Default, Effort::Max]
                .map(|effort| encode(&argb, width, height, effort).unwrap().len());
            assert!(sizes.is_sorted_by(|a, b| a >= b), "{width}×{height}: {sizes:?}");
        }
    }

    #[test]
    fn large_images_give_their_pixels_back() {
        // Over the size (smaller in tests) from which plans run one at a time.
        let (width, height) = (150, 120);
        let argb: Vec<u32> =
            (0..width * height).map(|i| 0xff00_0000 | (i / 5 % 300) << (i / 900 % 12)).collect();
        assert!(argb.len() > LARGE);
        let vp8l = encode(&argb, width, height, Effort::Default).unwrap();
        let bitstream = crate::riff::Bitstream::Lossless(&vp8l);
        let extras = crate::riff::Extras::default();
        let file = crate::riff::write(width, height, bitstream, extras).unwrap();
        assert!(crate::has_pixels(&crate::decode_own(&file).unwrap(), &argb));
    }
}
