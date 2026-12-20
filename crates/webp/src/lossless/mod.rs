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
use codes::{BitWriter, write_image, write_sub_image};
use transform::{
    apply_multipliers, apply_predictors, choose_multipliers, choose_predictors, index_image,
    palette, palette_deltas, subtract_green,
};

/// Largest width or height VP8L can store.
pub(crate) const MAX_SIDE: u32 = 16_384;
const ALL_MODES: [u8; 14] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

/// What a candidate does to the pixels before coding them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Color indexing, with the palette's indexes coded as they are.
    /// (Predicting the indexes, with the palette ordered so that touching
    /// colors get nearby indexes, was tried: it never won on our corpus.)
    Palette,
    /// Spatial prediction with tiles of `1 << bits`, optionally after
    /// subtracting green, followed by cross-color.
    Predict { subtract_green: bool, bits: u8 },
    /// Green subtracted from red and blue, nothing else: flat graphics with
    /// colors that vary together.
    SubtractGreen,
    /// The pixels as they are.
    Plain,
}

/// A coded image stream: transforms and the main image, without the VP8L
/// header, as the alpha chunk stores it too.
fn encode_plan(argb: &[u32], width: usize, plan: Plan, effort: Effort) -> BitWriter {
    let mut w = BitWriter::default();
    let mut image = argb.to_vec();
    let mut width_now = width;
    let height = argb.len() / width;
    match plan {
        Plan::Palette => {
            let colors = palette(argb).unwrap_or_default();
            w.put(1, 1);
            w.put(3, 2);
            w.put(colors.len().saturating_sub(1) as u32, 8);
            write_sub_image(&mut w, colors.len(), &palette_deltas(&colors));
            (image, width_now) = index_image(argb, width, &colors);
        }
        Plan::Predict { subtract_green: sg, bits } => {
            if sg {
                w.put(1, 1);
                w.put(2, 2);
                subtract_green(&mut image);
            }
            let modes = choose_predictors(&image, width, bits, &ALL_MODES);
            w.put(1, 1);
            w.put(0, 2);
            w.put(u32::from(bits) - 2, 3);
            let pixels: Vec<u32> =
                modes.iter().map(|&m| 0xff00_0000 | (u32::from(m) << 8)).collect();
            write_sub_image(&mut w, width.div_ceil(1 << bits), &pixels);
            apply_predictors(&mut image, width, bits, &modes);
            let cc_bits = (bits + 1).min(9);
            let multipliers = choose_multipliers(&image, width, cc_bits);
            if multipliers.iter().any(|m| *m != transform::Multipliers::default()) {
                w.put(1, 1);
                w.put(1, 2);
                w.put(u32::from(cc_bits) - 2, 3);
                let pixels: Vec<u32> = multipliers.iter().map(|m| m.to_pixel()).collect();
                write_sub_image(&mut w, width.div_ceil(1 << cc_bits), &pixels);
                apply_multipliers(&mut image, width, cc_bits, &multipliers);
            }
        }
        Plan::SubtractGreen => {
            w.put(1, 1);
            w.put(2, 2);
            subtract_green(&mut image);
        }
        Plan::Plain => {}
    }
    w.put(0, 1);
    let parse = refs::parse(&image, width_now, effort);
    // The main image with one group of codes, or meta codes per tile.
    let mut best = BitWriter::default();
    write_image(&mut best, width_now, &parse.symbols, parse.cache_bits, None, true);
    // Tile sizes from the smallest the tile count allows: small images get
    // small tiles.
    let smallest = cluster::tile_bits(width_now, height, 2);
    let tries: u8 = match effort {
        Effort::Fast => 1,
        Effort::Max => 5,
        _ => 3,
    };
    if parse.symbols.len() > 64 {
        for bits in (smallest..smallest + tries).filter(|&b| b <= 9) {
            let meta = cluster::cluster(&parse.symbols, width_now, height, parse.cache_bits, bits);
            if meta.tiles.iter().all(|&g| g == 0) {
                continue;
            }
            let mut candidate = BitWriter::default();
            write_image(
                &mut candidate,
                width_now,
                &parse.symbols,
                parse.cache_bits,
                Some(&meta),
                true,
            );
            if candidate.bit_len() < best.bit_len() {
                best = candidate;
            }
        }
    }
    w.append(&best);
    w
}

/// The plans worth trying for these pixels at this effort.
fn plans(argb: &[u32], width: usize, effort: Effort) -> Vec<Plan> {
    let mut plans = Vec::new();
    let colors = palette(argb).map_or(usize::MAX, |p| p.len());
    if colors <= 256 {
        plans.push(Plan::Palette);
    }
    // Predictor tiles as small as a bounded tile count allows (4×4 pixels
    // for small images), as libwebp chooses them at its slowest setting.
    let bits = cluster::tile_bits(width, argb.len() / width.max(1), 2).min(5);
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
/// over the candidate plans.
pub(crate) fn encode_stream(argb: &[u32], width: usize, effort: Effort) -> BitWriter {
    let plans = plans(argb, width, effort);
    let results = parallel::map(&plans, |&plan| encode_plan(argb, width, plan, effort));
    results.into_iter().min_by_key(BitWriter::bit_len).unwrap_or_default()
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
