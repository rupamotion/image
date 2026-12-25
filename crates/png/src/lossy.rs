//! Lossy PNG: reduces an image to a palette of at most 256 colors, with
//! dithering, when the result stays close enough to the original. The PNG
//! encoder then stores the palette image losslessly.
//!
//! Written in-house: a variance-based median cut picks the first palette,
//! k-means refines it, and Floyd–Steinberg error diffusion maps the pixels.
//! Colors are compared with alpha premultiplied and channels weighted by how
//! much the eye notices them.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use rupamotion_image_core::{Image, Limits, PixelFormat, Result, buffer};

use crate::memory::try_filled;

/// Channel weights for color distance (red, green, blue, alpha).
const WEIGHTS: [f32; 4] = [0.5, 1.0, 0.45, 1.0];
/// Most palette entries PNG allows.
const MAX_COLORS: usize = 256;
/// K-means refinement rounds after the median cut.
const KMEANS_ROUNDS: usize = 4;
/// Share of the quantization error passed on to neighbors: a little less than
/// all of it keeps the dither from adding noise that compresses badly.
const DITHER: f32 = 0.85;
/// Errors smaller than this (in distance units) are not passed on: in smooth
/// areas they would only flip pixels between two nearly equal colors.
const DEADZONE: f32 = 6.0;
/// Neighbor contrast at which dithering stops: texture hides the error.
const BUSY: f32 = 24.0;
/// Neighbor contrast that halves a color's weight when choosing the palette.
const IMPORTANCE: f32 = 4.0;
/// Fewest colors tried when searching for the smallest palette.
const MIN_COLORS: usize = 16;

/// Quality from 0 to 100 as the lowest acceptable peak signal-to-noise ratio
/// in dB, measured after a 2×2 blur so that dithering is judged as seen:
/// 80 is 38.5 dB (about where photographs stop showing a difference), 100
/// is 42.5 dB, which photographs rarely reach, so they stay lossless.
fn min_psnr(quality: u8) -> f32 {
    22.5 + 0.2 * f32::from(quality.min(100))
}

/// A color in distance space: premultiplied, weighted channels.
type Color = [f32; 4];

fn to_space([r, g, b, a]: [u8; 4]) -> Color {
    let alpha = f32::from(a) / 255.0;
    [
        f32::from(r) * alpha * WEIGHTS[0],
        f32::from(g) * alpha * WEIGHTS[1],
        f32::from(b) * alpha * WEIGHTS[2],
        f32::from(a) * WEIGHTS[3],
    ]
}

/// Back from distance space to 8-bit RGBA.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=255")]
fn from_space(c: Color) -> [u8; 4] {
    let a = (c[3] / WEIGHTS[3]).clamp(0.0, 255.0);
    let unpremultiply = |v: f32, w: f32| {
        if a < 0.5 { 0 } else { (v / w * 255.0 / a).round().clamp(0.0, 255.0) as u8 }
    };
    [
        unpremultiply(c[0], WEIGHTS[0]),
        unpremultiply(c[1], WEIGHTS[1]),
        unpremultiply(c[2], WEIGHTS[2]),
        a.round() as u8,
    ]
}

fn distance(a: &Color, b: &Color) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum()
}

/// A hasher for packed color keys, which are already well spread.
#[derive(Default)]
struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u32(&mut self, key: u32) {
        self.write_u64(u64::from(key));
    }

    fn write_u64(&mut self, key: u64) {
        self.0 = (self.0 ^ key).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

/// Similar colors pooled: their weight (pixel count) and summed position.
#[derive(Clone, Copy)]
struct Entry {
    color: Color,
    weight: f32,
}

/// Every opaque or translucent color, pooled at 5 bits per channel.
/// Smooth areas show every step between palette colors; busy ones hide them:
/// weighting colors by smoothness spends the palette where it shows.
fn histogram(pixels: &[[u8; 4]], busy: &[f32]) -> Vec<Entry> {
    let mut pooled: HashMap<u32, (f64, [f64; 4]), BuildHasherDefault<KeyHasher>> =
        HashMap::default();
    for (&pixel, &busy) in pixels.iter().zip(busy).filter(|(p, _)| p[3] > 0) {
        let weight = 1.0 / (1.0 + busy / IMPORTANCE);
        let [r, g, b, a] = pixel.map(|c| u32::from(c >> 3));
        let key = (r << 15) | (g << 10) | (b << 5) | a;
        let color = to_space(pixel);
        let weight = f64::from(weight);
        let slot = pooled.entry(key).or_insert((0.0, [0.0; 4]));
        slot.0 += weight;
        for (sum, c) in slot.1.iter_mut().zip(color) {
            *sum += f64::from(c) * weight;
        }
    }
    #[allow(clippy::cast_possible_truncation, reason = "means of f32 values")]
    let mut entries: Vec<Entry> = pooled
        .into_values()
        .map(|(weight, sums)| Entry {
            color: sums.map(|s| (s / weight) as f32),
            weight: weight as f32,
        })
        .collect();
    // A fixed order keeps the result independent of hashing.
    entries.sort_unstable_by(|a, b| {
        a.color.partial_cmp(&b.color).unwrap_or(std::cmp::Ordering::Equal)
    });
    entries
}

/// Weighted mean and total squared deviation along each channel.
fn stats(entries: &[Entry]) -> (Color, [f32; 4], f32) {
    let weight: f32 = entries.iter().map(|e| e.weight).sum();
    let mut mean = [0.0; 4];
    for e in entries {
        for (m, c) in mean.iter_mut().zip(e.color) {
            *m += c * e.weight;
        }
    }
    let mean = mean.map(|m| m / weight.max(f32::MIN_POSITIVE));
    let mut spread = [0.0; 4];
    for e in entries {
        for ((s, c), m) in spread.iter_mut().zip(e.color).zip(mean) {
            *s += (c - m) * (c - m) * e.weight;
        }
    }
    (mean, spread, weight)
}

/// Median cut: splits the box whose colors spread most, along its widest
/// channel at the weighted median, until there are `colors` boxes.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "box ranges lie within `entries` and hold at least two entries when split; \
              channel indexes are below 4"
)]
fn median_cut(entries: &mut [Entry], colors: usize) -> Vec<Color> {
    // Boxes as index ranges into `entries` with their total spread.
    let total = |range: &[Entry]| stats(range).1.iter().sum::<f32>();
    let mut boxes: Vec<(usize, usize, f32)> = vec![(0, entries.len(), total(entries))];
    while boxes.len() < colors {
        let Some((index, &(lo, hi, _))) = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.1 - b.0 > 1)
            .max_by(|a, b| a.1.2.total_cmp(&b.1.2))
        else {
            break;
        };
        let Some(range) = entries.get_mut(lo..hi) else { break };
        let (_, spread, weight) = stats(range);
        let axis = (0..4).max_by(|&a, &b| spread[a].total_cmp(&spread[b])).unwrap_or(1);
        range.sort_unstable_by(|a, b| a.color[axis].total_cmp(&b.color[axis]));
        let mut seen = 0.0;
        let half = weight / 2.0;
        let mut cut = range.len() / 2;
        for (i, e) in range.iter().enumerate() {
            seen += e.weight;
            if seen >= half {
                cut = i + 1;
                break;
            }
        }
        let cut = cut.clamp(1, range.len() - 1);
        let (left, right) = range.split_at(cut);
        let (left_spread, right_spread) = (total(left), total(right));
        if let Some(slot) = boxes.get_mut(index) {
            *slot = (lo, lo + cut, left_spread);
        }
        boxes.push((lo + cut, hi, right_spread));
    }
    boxes
        .iter()
        .filter_map(|&(lo, hi, _)| entries.get(lo..hi))
        .map(|range| stats(range).0)
        .collect()
}

/// Finds the nearest palette color quickly: entries sorted by the green
/// channel (the heaviest), searched outward from the closest green value.
struct Nearest {
    /// (green, palette index), sorted.
    by_green: Vec<(f32, u8)>,
    palette: Vec<Color>,
}

impl Nearest {
    #[allow(clippy::cast_possible_truncation, reason = "at most 256 palette entries")]
    fn new(palette: &[Color]) -> Self {
        let mut by_green: Vec<(f32, u8)> =
            palette.iter().enumerate().map(|(i, c)| (c[1], i as u8)).collect();
        by_green.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        Self { by_green, palette: palette.to_vec() }
    }

    fn find(&self, color: &Color) -> u8 {
        let start = self.by_green.partition_point(|&(g, _)| g < color[1]);
        let mut best = (f32::INFINITY, 0_u8);
        let mut check = |&(g, index): &(f32, u8)| -> bool {
            let dg = (g - color[1]) * (g - color[1]);
            if dg >= best.0 {
                return false;
            }
            if let Some(candidate) = self.palette.get(usize::from(index)) {
                let d = distance(candidate, color);
                if d < best.0 {
                    best = (d, index);
                }
            }
            true
        };
        let (below, above) = self.by_green.split_at(start);
        let (mut up, mut down) = (above.iter(), below.iter().rev());
        let (mut up_open, mut down_open) = (true, true);
        while up_open || down_open {
            if up_open {
                up_open = up.next().is_some_and(&mut check);
            }
            if down_open {
                down_open = down.next().is_some_and(&mut check);
            }
        }
        best.1
    }
}

/// Moves each palette color to the weighted mean of the colors nearest to it.
fn refine(palette: &mut [Color], entries: &[Entry]) {
    for _ in 0..KMEANS_ROUNDS {
        let nearest = Nearest::new(palette);
        let mut sums = vec![([0.0_f32; 4], 0.0_f32); palette.len()];
        for e in entries {
            if let Some((sum, weight)) = sums.get_mut(usize::from(nearest.find(&e.color))) {
                for (s, c) in sum.iter_mut().zip(e.color) {
                    *s += c * e.weight;
                }
                *weight += e.weight;
            }
        }
        for (color, (sum, weight)) in palette.iter_mut().zip(sums) {
            if weight > 0.0 {
                *color = sum.map(|s| s / weight);
            }
        }
    }
}

/// How busy the image is around each pixel: the largest color step to a
/// neighbor, in distance space. Noise and edges hide quantization error, so
/// dithering there only adds bytes; smooth areas need it against banding.
#[allow(clippy::arithmetic_side_effects, reason = "coordinates stay inside the image")]
fn activity(pixels: &[[u8; 4]], width: usize) -> Result<Vec<f32>> {
    let height = pixels.len() / width.max(1);
    let mut out = try_filled(0.0_f32, pixels.len())?;
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let Some(&p) = pixels.get(i) else { continue };
            let here = to_space(p);
            let mut most = 0.0_f32;
            for (dx, dy) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                else {
                    continue;
                };
                if nx >= width || ny >= height {
                    continue;
                }
                if let Some(&q) = pixels.get(ny * width + nx) {
                    most = most.max(distance(&here, &to_space(q)).sqrt());
                }
            }
            if let Some(slot) = out.get_mut(i) {
                *slot = most;
            }
        }
    }
    Ok(out)
}

/// Maps every pixel to the palette with error diffusion (serpentine
/// Floyd–Steinberg), returning palette indexes.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "x < width, rows hold width + 2 entries, pixel indexes are below width * height, \
              channel indexes are below 4"
)]
fn remap(
    pixels: &[[u8; 4]],
    width: usize,
    busy: &[f32],
    palette: &[Color],
    transparent: Option<u8>,
) -> Result<Vec<u8>> {
    let nearest = Nearest::new(palette);
    let mut out = buffer::try_zeroed(pixels.len())?;
    // Errors for this row and the next, with a column of padding each side.
    let mut errors = [try_filled([0.0; 4], width + 2)?, try_filled([0.0; 4], width + 2)?];
    for (y, row) in pixels.chunks_exact(width.max(1)).enumerate() {
        let forward = y % 2 == 0;
        errors[1].fill([0.0; 4]);
        for step in 0..width {
            let x = if forward { step } else { width - 1 - step };
            let pixel = row[x];
            let index = y * width + x;
            if pixel[3] == 0
                && let Some(t) = transparent
            {
                out[index] = t;
                continue;
            }
            let base = to_space(pixel);
            let mut want = base;
            for (w, e) in want.iter_mut().zip(errors[0][x + 1]) {
                *w += e;
            }
            // Keep the target a color that can exist.
            want[3] = want[3].clamp(0.0, 255.0 * WEIGHTS[3]);
            let alpha = want[3] / WEIGHTS[3] / 255.0;
            for c in 0..3 {
                want[c] = want[c].clamp(0.0, 255.0 * alpha * WEIGHTS[c]);
            }
            let chosen = nearest.find(&want);
            out[index] = chosen;
            let got = palette[usize::from(chosen)];
            let strength = if distance(&want, &got) < DEADZONE * DEADZONE {
                0.0
            } else {
                DITHER * busy.get(index).map_or(1.0, |&a| (1.0 - a / BUSY).clamp(0.0, 1.0))
            };
            let error: Color = std::array::from_fn(|c| (want[c] - got[c]) * strength);
            let (ahead, behind) = if forward { (x + 2, x) } else { (x, x + 2) };
            for c in 0..4 {
                errors[0][ahead][c] += error[c] * 7.0 / 16.0;
                errors[1][behind][c] += error[c] * 3.0 / 16.0;
                errors[1][x + 1][c] += error[c] * 5.0 / 16.0;
                errors[1][ahead][c] += error[c] / 16.0;
            }
        }
        errors.swap(0, 1);
    }
    Ok(out)
}

/// An image as palette indexes.
struct Mapped {
    indexes: Vec<u8>,
    palette: Vec<[u8; 4]>,
}

impl Mapped {
    fn color(&self, index: u8) -> [u8; 4] {
        self.palette.get(usize::from(index)).copied().unwrap_or([0; 4])
    }
}

/// Peak signal-to-noise ratio in dB between an image and its palette version
/// after a 2×2 box blur, in distance space, so that dithering patterns count
/// as the eye averages them. Blocks cut off by the right and bottom borders
/// average the pixels they have, and count for that many.
#[allow(clippy::arithmetic_side_effects, reason = "coordinates stay below width and height")]
fn blurred_psnr(pixels: &[[u8; 4]], mapped: &Mapped, width: usize) -> f32 {
    let height = pixels.len() / width.max(1);
    let (mut squared, mut count) = (0.0_f64, 0.0_f64);
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let (mut a, mut b, mut n) = ([0.0_f32; 4], [0.0_f32; 4], 0.0_f32);
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let at = (y + dy) * width + x + dx;
                if x + dx < width
                    && let (Some(&p), Some(&q)) = (pixels.get(at), mapped.indexes.get(at))
                {
                    let colors = to_space(p).into_iter().zip(to_space(mapped.color(q)));
                    for ((a, b), (p, q)) in a.iter_mut().zip(&mut b).zip(colors) {
                        *a += p;
                        *b += q;
                    }
                    n += 1.0;
                }
            }
            let mean = distance(&a.map(|s| s / n), &b.map(|s| s / n));
            squared += f64::from(mean) * f64::from(n);
            count += f64::from(n);
        }
    }
    if squared == 0.0 {
        return f32::INFINITY;
    }
    let mse = squared / count.max(1.0);
    #[allow(clippy::cast_possible_truncation, reason = "a ratio in dB")]
    let psnr = (10.0 * (255.0 * 255.0 / mse).log10()) as f32;
    psnr
}

/// Whether the pixels have no more colors than a palette holds, so that a
/// lossless one stores them exactly. All transparent pixels count as one.
fn few_colors(pixels: impl Iterator<Item = [u8; 4]>) -> bool {
    let mut distinct: HashSet<[u8; 4], BuildHasherDefault<KeyHasher>> = HashSet::default();
    let mut last = None;
    for p in pixels {
        // Neighbors often share a color.
        if last != Some(p) {
            last = Some(p);
            distinct.insert(if p[3] == 0 { [0; 4] } else { p });
            if distinct.len() > MAX_COLORS {
                return false;
            }
        }
    }
    true
}

/// The image reduced to at most 256 colors as RGBA 8-bit, or `None` when it
/// already has so few colors that lossless storage is as small, or when no
/// palette keeps it above `quality` (0 to 100).
///
/// # Errors
///
/// [`rupamotion_image_core::Error::OutOfMemory`] if buffers cannot be allocated.
pub(crate) fn quantize(image: &Image, quality: u8) -> Result<Option<Image>> {
    // 8-bit gray never has more than 256 colors.
    if image.pixel_format() == PixelFormat::Gray8 {
        return Ok(None);
    }
    let rgba = if image.pixel_format() == PixelFormat::Rgba8 {
        Cow::Borrowed(image)
    } else {
        Cow::Owned(image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?)
    };
    let width = usize::try_from(rgba.width()).unwrap_or(0);
    let pixels = rgba.data().as_chunks::<4>().0;
    if width == 0 || pixels.is_empty() || few_colors(pixels.iter().copied()) {
        return Ok(None);
    }
    let transparent = pixels.iter().any(|p| p[3] == 0);

    let busy = activity(pixels, width)?;
    let entries = histogram(pixels, &busy);
    let target = min_psnr(quality);

    // The full palette first; then halve it while the quality holds, since
    // fewer colors compress better (graphics often need far fewer than 256).
    let mut best: Option<Mapped> = None;
    let mut colors = MAX_COLORS;
    while colors >= MIN_COLORS {
        let attempt = attempt(pixels, width, &busy, &entries, colors, transparent)?;
        if blurred_psnr(pixels, &attempt, width) < target {
            break;
        }
        best = Some(attempt);
        colors /= 2;
    }
    let (width, height) = (rgba.width(), rgba.height());
    // Only the result is needed from here on.
    drop((busy, rgba));
    let Some(mapped) = best else { return Ok(None) };
    let mut data = buffer::try_with_capacity(mapped.indexes.len().saturating_mul(4))?;
    for &index in &mapped.indexes {
        data.extend_from_slice(&mapped.color(index));
    }
    Image::from_raw(width, height, PixelFormat::Rgba8, data, &Limits::UNLIMITED).map(Some)
}

/// The pixels mapped to a palette of `colors` entries (one of them reserved
/// for full transparency when the image has any).
fn attempt(
    pixels: &[[u8; 4]],
    width: usize,
    busy: &[f32],
    entries: &[Entry],
    colors: usize,
    transparent: bool,
) -> Result<Mapped> {
    let mut entries = entries.to_vec();
    let mut palette = median_cut(&mut entries, colors.saturating_sub(usize::from(transparent)));
    refine(&mut palette, &entries);
    let transparent_index = if transparent {
        palette.push([0.0; 4]);
        u8::try_from(palette.len().saturating_sub(1)).ok()
    } else {
        None
    };
    let indexes = remap(pixels, width, busy, &palette, transparent_index)?;
    Ok(Mapped { indexes, palette: palette.iter().map(|&c| from_space(c)).collect() })
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::arithmetic_side_effects,
    reason = "test pattern generators"
)]
mod tests {
    use super::{Image, Limits, Mapped, PixelFormat, blurred_psnr, quantize};

    fn gradient(width: u32, height: u32, alpha: bool) -> Image {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let a = if alpha { ((x * 255) / width.max(1)) as u8 } else { 255 };
                data.extend_from_slice(&[
                    (x % 256) as u8,
                    (y % 256) as u8,
                    ((x + y) % 256) as u8,
                    a,
                ]);
            }
        }
        Image::from_raw(width, height, PixelFormat::Rgba8, data, &Limits::UNLIMITED).unwrap()
    }

    fn colors(image: &Image) -> usize {
        let mut seen = std::collections::HashSet::new();
        for p in image.data().as_chunks::<4>().0 {
            seen.insert(*p);
        }
        seen.len()
    }

    #[test]
    fn reduces_to_a_palette_within_quality() {
        let image = gradient(256, 128, false);
        let quantized = quantize(&image, 50).unwrap().expect("a smooth gradient quantizes well");
        assert!(colors(&quantized) <= 256);
        assert_eq!((quantized.width(), quantized.height()), (256, 128));
    }

    #[test]
    fn measures_every_pixel() {
        let palette = vec![[0, 0, 0, 255], [255; 4]];
        // One wrong pixel in the last row and column of odd-sized images.
        for (width, height) in [(5, 3), (4, 3), (5, 2), (7, 1), (1, 7), (1, 1)] {
            let pixels = vec![[0, 0, 0, 255]; width * height];
            let mut indexes = vec![0; pixels.len()];
            assert!(
                blurred_psnr(
                    &pixels,
                    &Mapped { indexes: indexes.clone(), palette: palette.clone() },
                    width
                )
                .is_infinite()
            );
            *indexes.last_mut().unwrap() = 1;
            let mapped = Mapped { indexes, palette: palette.clone() };
            let psnr = blurred_psnr(&pixels, &mapped, width);
            assert!(psnr < 30.0, "{width}x{height}: {psnr}");
        }
    }

    #[test]
    fn single_rows_and_columns_keep_the_quality() {
        // Noise that 256 colors cannot hold at quality 100.
        let mut rng = 0x2545_F491_u32;
        let data: Vec<u8> = (0..2000 * 4)
            .map(|i| {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                if i % 4 == 3 { 255 } else { rng as u8 }
            })
            .collect();
        for (width, height) in [(2000, 1), (1, 2000)] {
            let image = Image::from_raw(
                width,
                height,
                PixelFormat::Rgba8,
                data.clone(),
                &Limits::UNLIMITED,
            )
            .unwrap();
            assert!(quantize(&image, 100).unwrap().is_none(), "{width}x{height}");
        }
    }

    #[test]
    fn keeps_transparency() {
        let mut image = gradient(64, 64, true);
        image.data_mut()[..4].copy_from_slice(&[9, 9, 9, 0]);
        let quantized = quantize(&image, 0).unwrap().expect("quantized");
        assert_eq!(quantized.data()[3], 0, "transparent stays transparent");
        assert!(colors(&quantized) <= 256);
    }

    #[test]
    fn leaves_few_color_images_lossless() {
        let data = [[255, 0, 0, 255], [0, 0, 255, 255]].repeat(32).concat();
        let image = Image::from_raw(8, 8, PixelFormat::Rgba8, data, &Limits::UNLIMITED).unwrap();
        assert!(quantize(&image, 100).unwrap().is_none());
    }

    #[test]
    fn refuses_when_quality_cannot_be_met() {
        let mut rng = 0x2545_F491_u32;
        let data: Vec<u8> = (0..128 * 128 * 4)
            .map(|i| {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                if i % 4 == 3 { 255 } else { rng as u8 }
            })
            .collect();
        let noise =
            Image::from_raw(128, 128, PixelFormat::Rgba8, data, &Limits::UNLIMITED).unwrap();
        assert!(quantize(&noise, 100).unwrap().is_none(), "noise cannot keep quality 100");
    }
}
