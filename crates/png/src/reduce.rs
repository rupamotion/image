//! Lossless reductions: finds the PNG color types and bit depths that store an
//! image exactly, and packs its pixels into unfiltered scanlines.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "sample values are at most 65535, depths at most 16, positions within a row"
)]

use std::collections::HashMap;

use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat, Result, buffer};

/// PNG color type values (IHDR byte 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorType {
    Gray = 0,
    Rgb = 2,
    Indexed = 3,
    GrayAlpha = 4,
    Rgba = 6,
}

/// How an image will be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) color: ColorType,
    /// Bits per sample: 1, 2, 4, 8 or 16.
    pub(crate) depth: u8,
    /// Palette entries as RGBA, for indexed images.
    pub(crate) palette: Vec<[u8; 4]>,
    /// The single fully transparent color, for gray or RGB without an alpha channel.
    pub(crate) key: Option<[u16; 3]>,
}

impl Plan {
    const fn channels(&self) -> usize {
        match self.color {
            ColorType::Gray | ColorType::Indexed => 1,
            ColorType::GrayAlpha => 2,
            ColorType::Rgb => 3,
            ColorType::Rgba => 4,
        }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels().saturating_mul(usize::from(self.depth))
    }

    /// Bytes per row of packed samples, without the filter byte.
    pub(crate) fn row_len(&self, width: u32) -> Result<usize> {
        usize::try_from(width)
            .ok()
            .and_then(|w| w.checked_mul(self.bits_per_pixel()))
            .map(|bits| bits.div_ceil(8))
            .ok_or(Error::Unrepresentable { reason: "PNG row too long" })
    }

    /// Distance in bytes to the corresponding byte of the previous pixel, as filters use it.
    pub(crate) fn filter_distance(&self) -> usize {
        (self.bits_per_pixel() / 8).max(1)
    }

    /// `PLTE` chunk data.
    pub(crate) fn plte(&self) -> Option<Vec<u8>> {
        (self.color == ColorType::Indexed)
            .then(|| self.palette.iter().flat_map(|&[r, g, b, _]| [r, g, b]).collect())
    }

    /// `tRNS` chunk data: palette alphas up to the last non-opaque entry, or the color key.
    pub(crate) fn trns(&self) -> Option<Vec<u8>> {
        if self.color == ColorType::Indexed {
            let used = self.palette.iter().rposition(|&[_, _, _, a]| a != 255)?;
            return Some(self.palette.iter().take(used + 1).map(|&[_, _, _, a]| a).collect());
        }
        let [r, g, b] = self.key?;
        Some(match self.color {
            ColorType::Gray => r.to_be_bytes().to_vec(),
            _ => [r, g, b].iter().flat_map(|v| v.to_be_bytes()).collect(),
        })
    }

    /// Bytes of the `PLTE` and `tRNS` chunks this plan adds, headers included.
    pub(crate) fn chunk_overhead(&self) -> usize {
        let chunk = |data: Option<Vec<u8>>| data.map_or(0, |d| d.len() + 12);
        chunk(self.plte()) + chunk(self.trns())
    }

    /// Rough output size, to try the most promising plans first.
    fn estimate(&self, pixels: usize) -> usize {
        let data = pixels.saturating_mul(self.bits_per_pixel()) / 8;
        data.saturating_add(self.palette.len().saturating_mul(4))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Alpha {
    /// Every pixel is opaque.
    None,
    /// Every non-opaque pixel is fully transparent with this RGB, which no
    /// opaque pixel has: a `tRNS` color key stores it exactly.
    Key([u16; 3]),
    /// A full alpha channel is needed.
    Full,
}

/// What an image needs, computed once and shared by every plan.
pub(crate) struct Analysis {
    /// The image as RGBA8, or RGBA16 when 8 bits would lose precision.
    pub(crate) canonical: Image,
    wide: bool,
    gray: bool,
    alpha: Alpha,
    /// Distinct RGBA colors with their counts, if 256 or fewer (8-bit only).
    colors: Option<Vec<([u8; 4], usize)>>,
}

/// Which PNG color types the result may use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Allowed {
    pub(crate) gray: bool,
    pub(crate) color: bool,
}

impl Allowed {
    pub(crate) const ANY: Self = Self { gray: true, color: true };
}

fn pixels(image: &Image) -> impl Iterator<Item = [u16; 4]> + '_ {
    let wide = image.pixel_format() == PixelFormat::Rgba16;
    let step = if wide { 8 } else { 4 };
    image.data().chunks_exact(step).map(move |p| match *p {
        [r, g, b, a] => [r, g, b, a].map(u16::from),
        [r0, r1, g0, g1, b0, b1, a0, a1] => [
            u16::from_ne_bytes([r0, r1]),
            u16::from_ne_bytes([g0, g1]),
            u16::from_ne_bytes([b0, b1]),
            u16::from_ne_bytes([a0, a1]),
        ],
        _ => [0; 4],
    })
}

pub(crate) fn analyze(image: &Image) -> Result<Analysis> {
    let wide = match image.pixel_format().bytes_per_channel() {
        1 => false,
        // 16-bit samples that are multiples of 257 have equal bytes and fit in 8 bits.
        2 => !image.data().as_chunks::<2>().0.iter().all(|[hi, lo]| hi == lo),
        _ => true,
    };
    let target = if wide { PixelFormat::Rgba16 } else { PixelFormat::Rgba8 };
    let canonical = image.to_pixel_format(target, &Limits::UNLIMITED)?;
    let max = if wide { u16::MAX } else { 255 };

    let gray = pixels(&canonical).all(|[r, g, b, _]| r == g && g == b);
    let mut alpha = Alpha::None;
    for [r, g, b, a] in pixels(&canonical) {
        alpha = match (alpha, a) {
            (_, a) if a == max => continue,
            (Alpha::None, 0) => Alpha::Key([r, g, b]),
            (Alpha::Key(key), 0) if key == [r, g, b] => Alpha::Key(key),
            _ => Alpha::Full,
        };
        if alpha == Alpha::Full {
            break;
        }
    }
    if let Alpha::Key(key) = alpha
        && pixels(&canonical).any(|[r, g, b, a]| a == max && [r, g, b] == key)
    {
        alpha = Alpha::Full;
    }

    let colors = if wide {
        None
    } else {
        // Colors in order of first appearance, so palette plans never depend on
        // the hash map's random order.
        let mut slots: HashMap<[u8; 4], usize> = HashMap::new();
        let mut colors: Vec<([u8; 4], usize)> = Vec::new();
        let mut fits = true;
        for &pixel in canonical.data().as_chunks::<4>().0 {
            let slot = *slots.entry(pixel).or_insert(colors.len());
            match colors.get_mut(slot) {
                Some((_, count)) => *count = count.saturating_add(1),
                None => colors.push((pixel, 1)),
            }
            if colors.len() > 256 {
                fits = false;
                break;
            }
        }
        fits.then_some(colors)
    };
    Ok(Analysis { canonical, wide, gray, alpha, colors })
}

/// Smallest gray depth whose levels include every value (8-bit input).
fn gray_depth(values: impl Iterator<Item = u16>) -> u8 {
    let mut depth = 1;
    for value in values {
        // Levels of depth d are multiples of 255 / (2^d - 1).
        while depth < 8 && value % (255 / ((1 << depth) - 1)) != 0 {
            depth *= 2;
        }
        if depth == 8 {
            break;
        }
    }
    depth
}

fn luma([r, g, b, _]: [u8; 4]) -> u32 {
    299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)
}

fn palette_plan(colors: &[([u8; 4], usize)], by_luma: bool) -> Plan {
    let mut sorted = colors.to_vec();
    // Non-opaque entries first, so the tRNS chunk stays short.
    sorted.sort_by(|(a, na), (b, nb)| {
        let order = (a[3] == 255).cmp(&(b[3] == 255));
        let key = if by_luma { luma(*a).cmp(&luma(*b)) } else { nb.cmp(na) };
        order.then(key).then(a.cmp(b))
    });
    let depth = match sorted.len() {
        0..=2 => 1,
        3..=4 => 2,
        5..=16 => 4,
        _ => 8,
    };
    Plan {
        color: ColorType::Indexed,
        depth,
        palette: sorted.into_iter().map(|(c, _)| c).collect(),
        key: None,
    }
}

/// A palette ordered so that colors that often touch get nearby indexes
/// (after Zeng et al., "An efficient color re-indexing scheme for palette-based
/// compression"): dithered and photographic palettes then filter and match
/// far better than sorted by count or brightness.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "indexes are below the palette length, at most 256; counts are u64"
)]
fn neighbor_plan(colors: &[([u8; 4], usize)], image: &Image) -> Plan {
    let n = colors.len();
    let index: HashMap<[u8; 4], usize> =
        colors.iter().enumerate().map(|(i, &(c, _))| (c, i)).collect();
    let width = usize::try_from(image.width()).unwrap_or(0).max(1);
    let ids: Vec<usize> = image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| index.get(p).copied().unwrap_or(0))
        .collect();
    // How often each pair of colors touches, left-right and up-down.
    let mut touch = vec![0_u64; n * n];
    for (i, &a) in ids.iter().enumerate() {
        let right = if (i + 1) % width != 0 { ids.get(i + 1) } else { None };
        for &b in right.into_iter().chain(ids.get(i + width)) {
            if a != b {
                touch[a * n + b] += 1;
                touch[b * n + a] += 1;
            }
        }
    }
    // Start from the pair that touches most, then grow the order at whichever
    // end the next color, the one most tied to those placed, fits better.
    let (mut first, mut second, mut most) = (0, usize::from(n > 1), 0);
    for a in 0..n {
        for b in a + 1..n {
            if touch[a * n + b] > most {
                (first, second, most) = (a, b, touch[a * n + b]);
            }
        }
    }
    let mut order = std::collections::VecDeque::from([first]);
    if second != first {
        order.push_back(second);
    }
    let mut placed = vec![false; n];
    let mut ties = vec![0_u64; n];
    for &p in &order {
        placed[p] = true;
        for c in 0..n {
            ties[c] += touch[p * n + c];
        }
    }
    while order.len() < n {
        let Some(next) = (0..n).filter(|&c| !placed[c]).max_by_key(|&c| (ties[c], usize::MAX - c))
        else {
            break;
        };
        // Closeness to each end, counting the nearest few entries most.
        let pull = |end: &mut dyn Iterator<Item = &usize>| -> u64 {
            end.take(4).zip([8_u64, 4, 2, 1]).map(|(&p, w)| touch[next * n + p] * w).sum()
        };
        let front = pull(&mut order.iter());
        let back = pull(&mut order.iter().rev());
        if front > back {
            order.push_front(next);
        } else {
            order.push_back(next);
        }
        placed[next] = true;
        for c in 0..n {
            ties[c] += touch[next * n + c];
        }
    }
    let mut plan = palette_plan(colors, false);
    plan.palette = order.into_iter().filter_map(|i| colors.get(i).map(|&(c, _)| c)).collect();
    plan
}

/// Lossless plans for the image, most promising first.
pub(crate) fn plans(analysis: &Analysis, effort: Effort, allowed: Allowed) -> Vec<Plan> {
    let wide_depth = if analysis.wide { 16 } else { 8 };
    let pixels = analysis.canonical.data().len() / if analysis.wide { 8 } else { 4 };
    let mut plans = Vec::new();

    if analysis.gray && allowed.gray {
        let plan = match analysis.alpha {
            Alpha::Full => Plan {
                color: ColorType::GrayAlpha,
                depth: wide_depth,
                palette: Vec::new(),
                key: None,
            },
            alpha => {
                let key = match alpha {
                    Alpha::Key(key) => Some(key),
                    _ => None,
                };
                let depth = if analysis.wide {
                    16
                } else {
                    let values = pixels_of(analysis).map(|[v, _, _, _]| v);
                    gray_depth(values.chain(key.map(|[v, _, _]| v)))
                };
                // Store the key in the units of the chosen depth.
                let scale = if depth < 8 { 255 / ((1 << depth) - 1) } else { 1 };
                let key = key.map(|[v, _, _]| [v / scale; 3]);
                Plan { color: ColorType::Gray, depth, palette: Vec::new(), key }
            }
        };
        plans.push(plan);
    }
    if allowed.color
        && let Some(colors) = &analysis.colors
    {
        let by_count = palette_plan(colors, false);
        let at = plans.len();
        if effort != Effort::Fast {
            if colors.len() > 2 {
                // The greedy order breaks ties by position, and the best seed
                // differs per image: grow it from first appearance and from count.
                let counted: Vec<_> = by_count.palette.iter().map(|&c| (c, 0)).collect();
                plans.push(neighbor_plan(colors, &analysis.canonical));
                plans.push(neighbor_plan(&counted, &analysis.canonical));
            }
            plans.push(palette_plan(colors, true));
        }
        plans.insert(at, by_count);
    }
    if allowed.color || plans.is_empty() {
        let (color, key) = match analysis.alpha {
            Alpha::None => (ColorType::Rgb, None),
            Alpha::Key(key) => (ColorType::Rgb, Some(key)),
            Alpha::Full => (ColorType::Rgba, None),
        };
        plans.push(Plan { color, depth: wide_depth, palette: Vec::new(), key });
    }

    plans.sort_by_key(|plan| plan.estimate(pixels));
    plans.dedup();
    let keep = match effort {
        Effort::Fast => 1,
        Effort::Default => 4,
        _ => plans.len(),
    };
    plans.truncate(keep);
    plans
}

fn pixels_of(analysis: &Analysis) -> impl Iterator<Item = [u16; 4]> + '_ {
    pixels(&analysis.canonical)
}

/// Packs the image into unfiltered scanlines for `plan`.
pub(crate) fn scanlines(plan: &Plan, analysis: &Analysis) -> Result<Vec<u8>> {
    let image = &analysis.canonical;
    let row_len = plan.row_len(image.width())?;
    let width = usize::try_from(image.width()).unwrap_or(0);
    let height = usize::try_from(image.height()).unwrap_or(0);
    let mut out = buffer::try_zeroed(row_len.checked_mul(height).ok_or(Error::OutOfMemory)?)?;
    let index: HashMap<[u8; 4], u8> = plan
        .palette
        .iter()
        .enumerate()
        .map(|(i, &color)| (color, u8::try_from(i).unwrap_or(0)))
        .collect();
    let depth = u32::from(plan.depth);
    let scale = if depth < 8 { 255 / ((1_u16 << depth) - 1) } else { 1 };

    let mut source = pixels_of(analysis);
    for row in out.chunks_exact_mut(row_len.max(1)).take(height) {
        let mut bit = 0_usize; // for depths below 8
        let mut byte = 0_usize; // for 8 and 16
        for [r, g, b, a] in source.by_ref().take(width) {
            let samples: &[u16] = match plan.color {
                ColorType::Indexed => {
                    let rgba = [r, g, b, a].map(|v| u8::try_from(v).unwrap_or(0));
                    &[u16::from(index.get(&rgba).copied().unwrap_or(0))]
                }
                ColorType::Gray => &[r / scale],
                ColorType::GrayAlpha => &[r, a],
                ColorType::Rgb => &[r, g, b],
                ColorType::Rgba => &[r, g, b, a],
            };
            for &sample in samples {
                match depth {
                    16 => {
                        for (dst, src) in row.iter_mut().skip(byte).zip(sample.to_be_bytes()) {
                            *dst = src;
                        }
                        byte += 2;
                    }
                    8 => {
                        if let Some(dst) = row.get_mut(byte) {
                            *dst = u8::try_from(sample).unwrap_or(u8::MAX);
                        }
                        byte += 1;
                    }
                    _ => {
                        let shift = 8 - depth - u32::try_from(bit % 8).unwrap_or(0);
                        if let Some(dst) = row.get_mut(bit / 8) {
                            *dst |= u8::try_from(sample).unwrap_or(0) << shift;
                        }
                        bit += usize::from(plan.depth);
                    }
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Allowed, ColorType, analyze, gray_depth, plans, scanlines};
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat};

    fn rgba(data: Vec<u8>) -> Image {
        let pixels = u32::try_from(data.len() / 4).unwrap();
        Image::from_raw(pixels, 1, PixelFormat::Rgba8, data, &Limits::default()).unwrap()
    }

    fn best(image: &Image) -> super::Plan {
        plans(&analyze(image).unwrap(), Effort::Max, Allowed::ANY).remove(0)
    }

    #[test]
    fn finds_the_smallest_gray_depth() {
        assert_eq!(gray_depth([0, 255].into_iter()), 1);
        assert_eq!(gray_depth([0, 85, 170].into_iter()), 2);
        assert_eq!(gray_depth([17, 34].into_iter()), 4);
        assert_eq!(gray_depth([1].into_iter()), 8);
    }

    #[test]
    fn picks_gray_palette_or_color() {
        // 64 pixels, so a palette's overhead is worth it.
        let bw = best(&rgba([0, 0, 0, 255, 255, 255, 255, 255].repeat(32)));
        assert_eq!((bw.color, bw.depth), (ColorType::Gray, 1));
        let two_colors = best(&rgba([255, 0, 0, 255, 0, 0, 255, 255].repeat(32)));
        assert_eq!((two_colors.color, two_colors.depth), (ColorType::Indexed, 1));
        let translucent = best(&rgba([1, 2, 3, 128, 4, 5, 6, 255].repeat(32)));
        assert_eq!(translucent.color, ColorType::Indexed);
        assert_eq!(translucent.trns(), Some(vec![128]));
    }

    #[test]
    fn uses_a_color_key_for_one_transparent_color() {
        let data: Vec<u8> = (0..300_u32)
            .flat_map(|i| {
                if i % 3 == 0 { [9, 9, 9, 0] } else { [(i % 251) as u8, 7, (i % 13) as u8, 255] }
            })
            .collect();
        let plan = best(&rgba(data));
        assert_eq!((plan.color, plan.key), (ColorType::Rgb, Some([9, 9, 9])));
        assert_eq!(plan.trns(), Some(vec![0, 9, 0, 9, 0, 9]));
    }

    #[test]
    fn respects_allowed_color_types() {
        let gray = rgba(vec![10, 10, 10, 255, 20, 20, 20, 255]);
        let plans = plans(
            &analyze(&gray).unwrap(),
            Effort::Max,
            super::Allowed { gray: false, color: true },
        );
        assert!(plans.iter().all(|p| p.color != ColorType::Gray));
    }

    #[test]
    fn packs_low_depth_rows() {
        // 10 pixels of 1-bit gray: two bytes, padded.
        let data: Vec<u8> =
            (0..10).flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let image = rgba(data);
        let analysis = analyze(&image).unwrap();
        let plan = plans(&analysis, Effort::Fast, Allowed::ANY).remove(0);
        assert_eq!((plan.color, plan.depth), (ColorType::Gray, 1));
        assert_eq!(scanlines(&plan, &analysis).unwrap(), vec![0b1010_1010, 0b1000_0000]);
    }
}
