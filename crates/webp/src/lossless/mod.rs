//! The VP8L lossless encoder.
//!
//! Each candidate plan of transforms (a palette, or subtract green with
//! spatial prediction and cross-color) is carried through the whole
//! pipeline: transforms chosen per tile, a near-optimal parse with a color
//! cache, and meta prefix codes per tile. The smallest stream wins.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "dimensions are at most 16384, so sizes and counts fit"
)]

mod cluster;
pub(crate) mod codes;
mod refs;
mod transform;

use rupamotion_image_core::{Effort, Error, Result};

use crate::parallel;
use codes::{BitWriter, Meta, write_image, write_sub_image};
use refs::Parse;
use transform::{
    apply_multipliers, apply_predictors, choose_multipliers, choose_predictors, index_image,
    palette, palette_deltas, subtract_green, touch_order,
};

/// Largest width or height VP8L can store.
pub(crate) const MAX_SIDE: u32 = 16_384;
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

/// A plan's transforms applied: their bits, and a parser of the image left
/// to code.
struct Prepared {
    transforms: BitWriter,
    parser: refs::Parser,
}

fn prepare(argb: &[u32], width: usize, plan: Plan, effort: Effort) -> Prepared {
    let mut w = BitWriter::default();
    let mut image = argb.to_vec();
    let mut width_now = width;
    match plan {
        Plan::Palette | Plan::PalettePredict { .. } => {
            let mut colors = palette(argb).unwrap_or_default();
            if matches!(plan, Plan::PalettePredict { .. }) {
                colors = touch_order(argb, width, &colors);
            }
            w.put(1, 1);
            w.put(3, 2);
            w.put(colors.len().saturating_sub(1) as u32, 8);
            write_sub_image(&mut w, colors.len(), &palette_deltas(&colors));
            (image, width_now) = index_image(argb, width, &colors);
            if let Plan::PalettePredict { bits } = plan {
                // Only green varies, so cross-color has nothing to do.
                predict(&mut w, &mut image, width_now, bits, false);
            }
        }
        Plan::Predict { subtract_green: sg, bits } => {
            if sg {
                w.put(1, 1);
                w.put(2, 2);
                subtract_green(&mut image);
            }
            predict(&mut w, &mut image, width, bits, true);
        }
        Plan::SubtractGreen => {
            w.put(1, 1);
            w.put(2, 2);
            subtract_green(&mut image);
        }
        Plan::Plain => {}
    }
    w.put(0, 1);
    Prepared { transforms: w, parser: refs::Parser::new(image, width_now, effort) }
}

/// A main image coded: its bits, and the parse and meta codes behind them.
struct Coded {
    bits: BitWriter,
    parse: Parse,
    meta: Option<Meta>,
}

/// `parse` coded with one group of codes and with meta codes at each tile
/// size tried: the smallest.
fn code(parser: &refs::Parser, parse: Parse, effort: Effort) -> Coded {
    let width = parser.width();
    let height = parser.pixels().len() / width;
    let mut bits = BitWriter::default();
    write_image(&mut bits, width, &parse.symbols, parse.cache_bits, None, true);
    let mut best = (bits, None);
    if parse.symbols.len() > 64 {
        // Tile sizes from the smallest the tile count allows: small images
        // get small tiles.
        let smallest = cluster::tile_bits(width, height, 2);
        let tries: u8 = match effort {
            Effort::Fast => 1,
            Effort::Max => 5,
            _ => 3,
        };
        for tile_bits in (smallest..smallest + tries).filter(|&b| b <= 9) {
            for meta in cluster::cluster(&parse.symbols, width, height, parse.cache_bits, tile_bits)
            {
                if meta.tiles.iter().all(|&g| g == 0) {
                    continue;
                }
                let mut bits = BitWriter::default();
                write_image(&mut bits, width, &parse.symbols, parse.cache_bits, Some(&meta), true);
                if bits.bit_len() < best.0.bit_len() {
                    best = (bits, Some(meta));
                }
            }
        }
    }
    Coded { bits: best.0, parse, meta: best.1 }
}

/// Codes `parse` with meta codes of tiles of `tile_bits` only: the smaller.
fn code_with_tiles(parser: &refs::Parser, parse: Parse, tile_bits: u8) -> Coded {
    let width = parser.width();
    let height = parser.pixels().len() / width;
    let mut best: Option<(BitWriter, Meta)> = None;
    for meta in cluster::cluster(&parse.symbols, width, height, parse.cache_bits, tile_bits) {
        let mut bits = BitWriter::default();
        write_image(&mut bits, width, &parse.symbols, parse.cache_bits, Some(&meta), true);
        if best.as_ref().is_none_or(|(b, _)| bits.bit_len() < b.bit_len()) {
            best = Some((bits, meta));
        }
    }
    let (bits, meta) = best.unzip();
    Coded { bits: bits.unwrap_or_default(), parse, meta }
}

/// Tries more for a plan worth it: further parses, and parses under the
/// costs of the meta codes found (twice, each from the last), keeping the
/// smallest main image.
fn refine(prepared: &Prepared, first: Coded, effort: Effort) -> BitWriter {
    let parser = &prepared.parser;
    let mut best = first;
    for parse in parser.more(&best.parse) {
        let coded = code(parser, parse, effort);
        if coded.bits.bit_len() < best.bits.bit_len() {
            best = coded;
        }
    }
    let Some(meta) = &best.meta else {
        return best.bits;
    };
    let tile_bits = meta.bits;
    let mut last: Option<Coded> = None;
    for _ in 0..2 {
        let from = last.as_ref().unwrap_or(&best);
        let Some(meta) = &from.meta else {
            break;
        };
        let Some(parse) = parser.reparse(&from.parse, meta) else {
            break;
        };
        let coded = code_with_tiles(parser, parse, tile_bits);
        if coded.bits.bit_len() < best.bits.bit_len() {
            best = coded;
            last = None;
        } else {
            last = Some(coded);
        }
    }
    best.bits
}

/// Writes a predictor transform with tiles of `1 << bits` and applies it,
/// followed by cross-color if `cross_color` and it helps.
fn predict(w: &mut BitWriter, image: &mut [u32], width: usize, bits: u8, cross_color: bool) {
    let modes = choose_predictors(image, width, bits, &ALL_MODES);
    w.put(1, 1);
    w.put(0, 2);
    w.put(u32::from(bits) - 2, 3);
    let pixels: Vec<u32> = modes.iter().map(|&m| 0xff00_0000 | (u32::from(m) << 8)).collect();
    write_sub_image(w, width.div_ceil(1 << bits), &pixels);
    apply_predictors(image, width, bits, &modes);
    if !cross_color {
        return;
    }
    let cc_bits = (bits + 1).min(9);
    let multipliers = choose_multipliers(image, width, cc_bits);
    if multipliers.iter().any(|m| *m != transform::Multipliers::default()) {
        w.put(1, 1);
        w.put(1, 2);
        w.put(u32::from(cc_bits) - 2, 3);
        let pixels: Vec<u32> = multipliers.iter().map(|m| m.to_pixel()).collect();
        write_sub_image(w, width.div_ceil(1 << cc_bits), &pixels);
        apply_multipliers(image, width, cc_bits, &multipliers);
    }
}

/// The plans worth trying for these pixels at this effort.
fn plans(argb: &[u32], width: usize, effort: Effort) -> Vec<Plan> {
    let mut plans = Vec::new();
    let colors = palette(argb).map_or(usize::MAX, |p| p.len());
    let height = argb.len() / width.max(1);
    if colors <= 256 {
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

/// The smallest coded image stream (transforms and main image, no header)
/// over the candidate plans. Every plan is coded once; past the fast effort,
/// those within 10 % of the smallest are then refined (a better parse can
/// overtake by that much).
pub(crate) fn encode_stream(argb: &[u32], width: usize, effort: Effort) -> BitWriter {
    let plans = plans(argb, width, effort);
    let firsts = parallel::map(&plans, |&plan| {
        let prepared = prepare(argb, width, plan, effort);
        let parse = prepared.parser.parse();
        let coded = code(&prepared.parser, parse, effort);
        (prepared, coded)
    });
    let size = |(p, c): &(Prepared, Coded)| p.transforms.bit_len() + c.bits.bit_len();
    let smallest = firsts.iter().map(size).min().unwrap_or(0);
    let mut results = Vec::new();
    let mut worth = Vec::new();
    for first in firsts {
        if effort != Effort::Fast && size(&first) * 100 <= smallest * 110 {
            worth.push(first);
        } else {
            let (mut w, c) = first;
            w.transforms.append(&c.bits);
            results.push(w.transforms);
        }
    }
    let cells: Vec<std::sync::Mutex<Option<(Prepared, Coded)>>> =
        worth.into_iter().map(|f| std::sync::Mutex::new(Some(f))).collect();
    results.extend(parallel::map(&cells, |cell| {
        let taken = cell.lock().ok().and_then(|mut c| c.take());
        let Some((prepared, first)) = taken else {
            return BitWriter::default();
        };
        let main = refine(&prepared, first, effort);
        let mut w = prepared.transforms;
        w.append(&main);
        w
    }));
    results
        .into_iter()
        .filter(|w| w.bit_len() > 0)
        .min_by_key(BitWriter::bit_len)
        .unwrap_or_default()
}

/// Encodes ARGB pixels as a `VP8L` chunk payload.
///
/// # Errors
///
/// [`Error::Unrepresentable`] when a side exceeds 16384 pixels.
pub(crate) fn encode(argb: &[u32], width: u32, height: u32, effort: Effort) -> Result<Vec<u8>> {
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Unrepresentable {
            reason: "lossless WebP sides are at most 16384 pixels",
        });
    }
    let mut w = BitWriter::default();
    w.put(0x2f, 8);
    w.put(width - 1, 14);
    w.put(height - 1, 14);
    w.put(u32::from(argb.iter().any(|&p| p >> 24 != 0xff)), 1);
    w.put(0, 3);
    w.append(&encode_stream(argb, width as usize, effort));
    Ok(w.finish())
}
