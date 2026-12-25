//! Lossless reductions: finds the PNG color types and bit depths that store an
//! image exactly, and packs its pixels into unfiltered scanlines.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "sample values are at most 65535, depths at most 16, positions within a row"
)]

use std::borrow::Cow;
use std::ops::Range;

use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat, Result, buffer};

use crate::filter::Rows;
use crate::memory::try_filled;
use crate::reindex::Touches;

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

    /// Whether index `i` of the palette always means gray level `i`.
    fn lists_gray_levels(&self) -> bool {
        self.color == ColorType::Indexed
            && self.depth <= 8
            && (0_u32..).zip(&self.palette).all(|(level, &color)| {
                let value = u8::try_from(level * 255 / ((1 << self.depth) - 1)).unwrap_or(255);
                color == [value, value, value, 255]
            })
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

/// One pixel as RGBA samples of 8 bits, or 16 when the source is wide.
pub(crate) type Pixel = [u16; 4];

/// An image read row by row as [`Pixel`]s straight from its own layout, as a
/// converted copy would take several times the memory of a gray image.
pub(crate) struct Source<'a> {
    image: Cow<'a, Image>,
    /// 8 bits per sample would lose precision.
    pub(crate) wide: bool,
}

impl<'a> Source<'a> {
    fn new(image: &'a Image) -> Result<Self> {
        let image = if image.pixel_format().bytes_per_channel() <= 2 {
            Cow::Borrowed(image)
        } else {
            // Float samples are stored as 16-bit.
            Cow::Owned(image.to_pixel_format(PixelFormat::Rgba16, &Limits::UNLIMITED)?)
        };
        // 16-bit samples that are multiples of 257 have equal bytes and fit in 8 bits.
        let wide = image.pixel_format().bytes_per_channel() == 2
            && !image.data().as_chunks::<2>().0.iter().all(|[hi, lo]| hi == lo);
        Ok(Self { image, wide })
    }

    pub(crate) fn width(&self) -> usize {
        usize::try_from(self.image.width()).unwrap_or(0)
    }

    pub(crate) fn height(&self) -> usize {
        usize::try_from(self.image.height()).unwrap_or(0)
    }

    /// The value of an opaque alpha sample.
    const fn max(&self) -> u16 {
        if self.wide { u16::MAX } else { 255 }
    }

    /// Reads row `r` into `out`, one entry per pixel.
    pub(crate) fn row(&self, r: usize, out: &mut [Pixel]) {
        let format = self.image.pixel_format();
        let len = self.width() * usize::from(format.bytes_per_pixel());
        let data = self.image.data().get(r * len..(r + 1) * len).unwrap_or_default();
        let (channels, max) = (format.channels(), self.max());
        match (format.bytes_per_channel(), self.wide) {
            (1, _) => unpack(data, channels, max, |[v]| u16::from(v), out),
            (_, true) => unpack(data, channels, max, u16::from_ne_bytes, out),
            // Both bytes are equal.
            (_, false) => unpack(data, channels, max, |[v, _]| u16::from(v), out),
        }
    }
}

/// Reads packed samples of `N` bytes, 1 to 4 per pixel, into pixels.
pub(crate) fn unpack<const N: usize>(
    data: &[u8],
    channels: u8,
    max: u16,
    sample: impl Fn([u8; N]) -> u16,
    out: &mut [Pixel],
) {
    let samples = data.as_chunks::<N>().0;
    match channels {
        1 => {
            for (dst, &g) in out.iter_mut().zip(samples) {
                let g = sample(g);
                *dst = [g, g, g, max];
            }
        }
        2 => {
            for (dst, &[g, a]) in out.iter_mut().zip(samples.as_chunks::<2>().0) {
                let g = sample(g);
                *dst = [g, g, g, sample(a)];
            }
        }
        3 => {
            for (dst, &[r, g, b]) in out.iter_mut().zip(samples.as_chunks::<3>().0) {
                *dst = [sample(r), sample(g), sample(b), max];
            }
        }
        _ => {
            for (dst, &rgba) in out.iter_mut().zip(samples.as_chunks::<4>().0) {
                *dst = rgba.map(&sample);
            }
        }
    }
}

/// What an image needs, computed once and shared by every plan.
pub(crate) struct Analysis<'a> {
    pub(crate) source: Source<'a>,
    gray: bool,
    /// Smallest depth that holds every gray value (only valid with `gray`).
    gray_depth: u8,
    alpha: Alpha,
    /// Distinct RGBA colors with their counts, in order of first appearance,
    /// if 256 or fewer (8-bit only).
    colors: Option<Colors>,
}

/// Distinct colors with their pixel counts.
type Colors = Vec<([u8; 4], usize)>;

/// Slots in a [`ColorTable`]: four per color at most, so probes stay short.
const COLOR_SLOTS: usize = 1024;

/// Indexes of up to 256 colors by color: open addressing over a small table,
/// far quicker than a general hash map for a lookup per pixel.
struct ColorTable {
    /// (color, index + 1), with 0 for an empty slot.
    slots: Vec<(u32, u16)>,
}

impl ColorTable {
    fn new() -> Self {
        Self { slots: vec![(0, 0); COLOR_SLOTS] }
    }

    /// The table that gives each of `colors` its position in the list.
    fn of(colors: impl IntoIterator<Item = [u8; 4]>) -> Self {
        let mut table = Self::new();
        for (i, color) in colors.into_iter().enumerate() {
            table.index(color, i);
        }
        table
    }

    fn first_slot(key: u32) -> usize {
        usize::try_from(key.wrapping_mul(0x9E37_79B1) >> 22).unwrap_or(0)
    }

    /// The index of `color`, given `next` if it is new; None once the table
    /// holds 256 colors and `color` is not one of them.
    fn index(&mut self, color: [u8; 4], next: usize) -> Option<usize> {
        let key = u32::from_le_bytes(color);
        let mut slot = Self::first_slot(key);
        loop {
            match self.slots.get_mut(slot % COLOR_SLOTS) {
                Some(&mut (k, index)) if index != 0 && k == key => {
                    return Some(usize::from(index) - 1);
                }
                Some(entry) if entry.1 == 0 => {
                    let index = u16::try_from(next).ok().filter(|&i| i < 256)?;
                    *entry = (key, index + 1);
                    return Some(next);
                }
                Some(_) => slot = slot.wrapping_add(1),
                None => return None,
            }
        }
    }

    /// The index of `color`, or 0 if it is not in the table.
    fn find(&self, color: [u8; 4]) -> u8 {
        let key = u32::from_le_bytes(color);
        let mut slot = Self::first_slot(key);
        loop {
            match self.slots.get(slot % COLOR_SLOTS) {
                Some(&(k, index)) if index != 0 && k == key => {
                    return u8::try_from(index - 1).unwrap_or(0);
                }
                Some(&(_, index)) if index != 0 => slot = slot.wrapping_add(1),
                _ => return 0,
            }
        }
    }

    /// The index of each pixel's color. Neighbors often share a color, so
    /// the last one is checked first.
    fn indexes<'p>(&'p self, pixels: &'p [Pixel]) -> impl Iterator<Item = u8> + 'p {
        let mut last = None;
        pixels.iter().map(move |&pixel| match last {
            Some((color, index)) if color == pixel => index,
            _ => {
                let index = self.find(narrow(pixel));
                last = Some((pixel, index));
                index
            }
        })
    }
}

/// A pixel of a source that is not wide, as bytes.
fn narrow(pixel: Pixel) -> [u8; 4] {
    pixel.map(|v| u8::try_from(v).unwrap_or(u8::MAX))
}

/// Which PNG color types the result may use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Allowed {
    pub(crate) gray: bool,
    pub(crate) color: bool,
}

impl Allowed {
    pub(crate) const ANY: Self = Self { gray: true, color: true };
    pub(crate) const GRAY: Self = Self { gray: true, color: false };
    pub(crate) const COLOR: Self = Self { gray: false, color: true };
}

pub(crate) fn analyze(image: &Image) -> Result<Analysis<'_>> {
    let source = Source::new(image)?;
    let max = source.max();
    let (mut gray, mut depth, mut alpha) = (true, 1, Alpha::None);
    let mut table = ColorTable::new();
    let mut colors: Option<Colors> = (!source.wide).then(Vec::new);
    let mut last: Option<(Pixel, usize)> = None;
    let mut row = try_filled([0; 4], source.width())?;
    for r in 0..source.height() {
        if !gray && alpha == Alpha::Full && colors.is_none() {
            break; // Nothing left to find out.
        }
        source.row(r, &mut row);
        for &pixel in &row {
            // Neighbors often share a color, and a repeat says nothing new.
            if let Some((color, index)) = last
                && color == pixel
            {
                if let Some((_, count)) = colors.as_mut().and_then(|c| c.get_mut(index)) {
                    *count = count.saturating_add(1);
                }
                continue;
            }
            let [red, green, blue, a] = pixel;
            gray &= red == green && green == blue;
            if gray && depth < 8 {
                depth = depth.max(gray_depth(red));
            }
            alpha = match (alpha, a) {
                (alpha, a) if a == max => alpha,
                (Alpha::None, 0) => Alpha::Key([red, green, blue]),
                (Alpha::Key(key), 0) if key == [red, green, blue] => Alpha::Key(key),
                _ => Alpha::Full,
            };
            let mut index = 0;
            if let Some(list) = &mut colors {
                match table.index(narrow(pixel), list.len()) {
                    Some(i) => {
                        index = i;
                        match list.get_mut(i) {
                            Some((_, count)) => *count = count.saturating_add(1),
                            None => list.push((narrow(pixel), 1)),
                        }
                    }
                    None => colors = None,
                }
            }
            last = Some((pixel, index));
        }
    }
    // An opaque pixel of the key's color rules the key out.
    if let Alpha::Key([red, green, blue]) = alpha {
        let clash = [red, green, blue, max];
        let clashes = match &colors {
            Some(colors) => colors.iter().any(|&(color, _)| color == narrow(clash)),
            None => (0..source.height()).any(|r| {
                source.row(r, &mut row);
                row.contains(&clash)
            }),
        };
        if clashes {
            alpha = Alpha::Full;
        }
    }
    Ok(Analysis { gray_depth: if source.wide { 16 } else { depth }, source, gray, alpha, colors })
}

/// Smallest gray depth with a level for `value` (8-bit input). Levels of a
/// smaller depth are levels of every larger one.
const fn gray_depth(value: u16) -> u8 {
    // Levels of depth d are multiples of 255 / (2^d - 1).
    if value.is_multiple_of(255) {
        1
    } else if value.is_multiple_of(85) {
        2
    } else if value.is_multiple_of(17) {
        4
    } else {
        8
    }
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

/// `base` with its palette reordered so that colors which often touch get
/// nearby indexes (see [`crate::reindex`]), in the two ways that each win on
/// some dithering patterns: Zeng's order refined by swaps, grown from first
/// appearance, and Zeng's original order grown from `base`'s order (by count).
fn neighbor_plans(
    base: &Plan,
    colors: &[([u8; 4], usize)],
    source: &Source<'_>,
) -> Result<[Plan; 2]> {
    let reorder = |list: &[[u8; 4]], order: Vec<usize>| {
        let mut plan = base.clone();
        plan.palette = order.into_iter().filter_map(|i| list.get(i).copied()).collect();
        plan
    };
    let seen: Vec<[u8; 4]> = colors.iter().map(|&(c, _)| c).collect();
    let touches = count_touches(&seen, source)?;
    let mut refined = touches.zeng();
    touches.refine(&mut refined, SWAP_REACH);
    // `base` lists the same colors by count.
    let by_count = touches.reordered(&positions(&base.palette, &seen));
    Ok([reorder(&seen, refined), reorder(&base.palette, by_count.zeng_ends())])
}

/// How often each two of `colors`, which are all the image has, touch in it.
fn count_touches(colors: &[[u8; 4]], source: &Source<'_>) -> Result<Touches> {
    let table = ColorTable::of(colors.iter().copied());
    let mut touches = Touches::new(colors.len());
    let mut pixels = try_filled([0; 4], source.width())?;
    let (mut above, mut ids) = (Vec::new(), buffer::try_zeroed(source.width())?);
    for r in 0..source.height() {
        source.row(r, &mut pixels);
        for (id, index) in ids.iter_mut().zip(table.indexes(&pixels)) {
            *id = index;
        }
        touches.add_row(&above, &ids);
        if above.is_empty() {
            above = buffer::try_zeroed(ids.len())?;
        }
        std::mem::swap(&mut above, &mut ids);
    }
    Ok(touches)
}

/// Where each of `colors` is in `list` (0 if absent).
fn positions(colors: &[[u8; 4]], list: &[[u8; 4]]) -> Vec<usize> {
    colors.iter().map(|c| list.iter().position(|l| l == c).unwrap_or(0)).collect()
}

/// How far apart palette entries may be swapped when refining an order: wider
/// finds slightly better orders at a cost that grows with it.
const SWAP_REACH: usize = 16;

/// Lossless plans for the image, most promising first.
pub(crate) fn plans(
    analysis: &Analysis<'_>,
    effort: Effort,
    allowed: Allowed,
) -> Result<Vec<Plan>> {
    let source = &analysis.source;
    let wide_depth = if source.wide { 16 } else { 8 };
    let pixels = source.width().saturating_mul(source.height());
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
                let depth = analysis.gray_depth;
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
                plans.extend(neighbor_plans(&by_count, colors, source)?);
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
    // A palette that lists the gray levels in order gives the same scanlines
    // as gray does, plus the palette.
    if let Some(gray) = plans.iter().find(|p| p.color == ColorType::Gray && p.key.is_none()) {
        let depth = gray.depth;
        plans.retain(|p| p.depth != depth || !p.lists_gray_levels());
    }
    let keep = match effort {
        Effort::Fast => 1,
        Effort::Default => 4,
        _ => plans.len(),
    };
    plans.truncate(keep);
    Ok(plans)
}

/// Packs the image into a plan's unfiltered scanlines, one row at a time.
pub(crate) struct Packer<'a> {
    pub(crate) plan: Plan,
    source: &'a Source<'a>,
    row_len: usize,
    /// Positions of the palette's colors.
    table: ColorTable,
}

impl<'a> Packer<'a> {
    pub(crate) fn new(plan: Plan, source: &'a Source<'a>) -> Result<Self> {
        let row_len = plan.row_len(source.image.width())?;
        row_len.checked_mul(source.height()).ok_or(Error::OutOfMemory)?;
        let table = ColorTable::of(plan.palette.iter().copied());
        Ok(Self { plan, source, row_len, table })
    }

    fn pack(&self, pixels: &[Pixel], out: &mut [u8]) {
        let (depth, wide) = (self.plan.depth, self.plan.depth == 16);
        match self.plan.color {
            ColorType::Indexed => pack_bits(depth, self.table.indexes(pixels), out),
            ColorType::Gray if depth < 8 => {
                let scale = 255 / ((1 << depth) - 1);
                let levels = pixels.iter().map(|&[v, ..]| u8::try_from(v / scale).unwrap_or(0));
                pack_bits(depth, levels, out);
            }
            ColorType::Gray => pack_samples(pixels, wide, |[v, ..]| [v], out),
            ColorType::GrayAlpha => pack_samples(pixels, wide, |[v, _, _, a]| [v, a], out),
            ColorType::Rgb => pack_samples(pixels, wide, |[r, g, b, _]| [r, g, b], out),
            ColorType::Rgba => pack_samples(pixels, wide, |rgba| rgba, out),
        }
    }
}

impl Rows for Packer<'_> {
    fn row_len(&self) -> usize {
        self.row_len
    }

    fn rows(&self) -> usize {
        self.source.height()
    }

    fn distance(&self) -> usize {
        self.plan.filter_distance()
    }

    fn for_rows(&self, rows: Range<usize>, each: &mut dyn FnMut(&[u8])) -> Result<()> {
        let mut pixels = try_filled([0; 4], self.source.width())?;
        let mut packed = buffer::try_zeroed(self.row_len)?;
        for r in rows {
            self.source.row(r, &mut pixels);
            self.pack(&pixels, &mut packed);
            each(&packed);
        }
        Ok(())
    }
}

/// Packs values of `depth` bits (1, 2, 4 or 8), high bits first, padding the
/// last byte with zeros.
fn pack_bits(depth: u8, mut values: impl Iterator<Item = u8>, out: &mut [u8]) {
    for dst in out {
        let mut byte = 0;
        let mut shift = 8;
        while shift > 0 {
            shift -= depth;
            byte |= values.next().unwrap_or(0) << shift;
        }
        *dst = byte;
    }
}

/// Packs the `C` samples `pick` takes from each pixel at 8 or (`wide`) 16 bits.
fn pack_samples<const C: usize>(
    pixels: &[Pixel],
    wide: bool,
    pick: impl Fn(Pixel) -> [u16; C],
    out: &mut [u8],
) {
    if wide {
        let samples = out.as_chunks_mut::<2>().0.as_chunks_mut::<C>().0;
        for (dst, &pixel) in samples.iter_mut().zip(pixels) {
            *dst = pick(pixel).map(u16::to_be_bytes);
        }
    } else {
        for (dst, &pixel) in out.as_chunks_mut::<C>().0.iter_mut().zip(pixels) {
            // The low byte is the whole value.
            *dst = pick(pixel).map(|v| v.to_le_bytes()[0]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Allowed, ColorType, Packer, analyze, gray_depth, plans};
    use crate::filter::Rows;
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat};

    fn rgba(data: Vec<u8>) -> Image {
        let pixels = u32::try_from(data.len() / 4).unwrap();
        Image::from_raw(pixels, 1, PixelFormat::Rgba8, data, &Limits::default()).unwrap()
    }

    fn best(image: &Image) -> super::Plan {
        plans(&analyze(image).unwrap(), Effort::Max, Allowed::ANY).unwrap().remove(0)
    }

    #[test]
    fn finds_the_smallest_gray_depth() {
        let depth = |values: &[u16]| values.iter().map(|&v| gray_depth(v)).max().unwrap();
        assert_eq!(depth(&[0, 255]), 1);
        assert_eq!(depth(&[0, 85, 170, 255]), 2);
        assert_eq!(depth(&[17, 34, 85]), 4);
        assert_eq!(depth(&[0, 1]), 8);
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
    fn drops_a_palette_that_repeats_gray() {
        let bw = rgba([0, 0, 0, 255, 255, 255, 255, 255].repeat(32));
        let plans = plans(&analyze(&bw).unwrap(), Effort::Max, Allowed::ANY).unwrap();
        let black_first = |p: &super::Plan| p.palette.first() == Some(&[0, 0, 0, 255]);
        assert!(plans.iter().any(|p| p.color == ColorType::Gray));
        assert!(!plans.iter().any(black_first));
    }

    #[test]
    fn reads_the_image_in_place() {
        // No converted copy, which would take four times a gray image's memory.
        for format in [PixelFormat::Gray8, PixelFormat::Rgb8, PixelFormat::GrayAlpha16] {
            let image = Image::new(9, 5, format, &Limits::default()).unwrap();
            let analysis = analyze(&image).unwrap();
            assert!(matches!(analysis.source.image, super::Cow::Borrowed(_)), "{format:?}");
        }
    }

    #[test]
    fn respects_allowed_color_types() {
        let gray = rgba(vec![10, 10, 10, 255, 20, 20, 20, 255]);
        let plans = plans(&analyze(&gray).unwrap(), Effort::Max, Allowed::COLOR).unwrap();
        assert!(plans.iter().all(|p| p.color != ColorType::Gray));
    }

    #[test]
    fn packs_low_depth_rows() {
        // 10 pixels of 1-bit gray: two bytes, padded.
        let data: Vec<u8> =
            (0..10).flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }).collect();
        let image = rgba(data);
        let analysis = analyze(&image).unwrap();
        let plan = plans(&analysis, Effort::Fast, Allowed::ANY).unwrap().remove(0);
        assert_eq!((plan.color, plan.depth), (ColorType::Gray, 1));
        let packer = Packer::new(plan, &analysis.source).unwrap();
        let mut rows = Vec::new();
        packer.for_rows(0..1, &mut |row| rows.extend_from_slice(row)).unwrap();
        assert_eq!(rows, vec![0b1010_1010, 0b1000_0000]);
    }
}
