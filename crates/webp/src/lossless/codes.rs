//! The entropy side of VP8L: the bit writer, symbols, histograms and their
//! estimated cost, and writing prefix codes and coded images.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "symbols are below their alphabet sizes, counts below the pixel count"
)]

use crate::huffman::{canonical_codes, code_lengths};

/// Literal values of one channel.
pub(crate) const NUM_LITERAL: usize = 256;
/// Length prefix codes.
pub(crate) const NUM_LENGTH: usize = 24;
/// Distance prefix codes.
pub(crate) const NUM_DISTANCE: usize = 40;
/// Longest copy.
pub(crate) const MAX_LENGTH: usize = 4096;
/// Order in which the code-length code's lengths are written.
const CODE_LENGTH_ORDER: [usize; 19] =
    [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// Writes bits least significant first, as VP8L reads them.
#[derive(Debug, Default)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    acc: u64,
    filled: u32,
}

impl BitWriter {
    pub(crate) fn put(&mut self, value: u32, bits: u32) {
        debug_assert!(bits <= 32 && (bits == 32 || value >> bits == 0));
        self.acc |= u64::from(value) << self.filled;
        self.filled += bits;
        while self.filled >= 8 {
            self.bytes.push(self.acc as u8);
            self.acc >>= 8;
            self.filled -= 8;
        }
    }

    pub(crate) fn bit_len(&self) -> usize {
        self.bytes.len() * 8 + self.filled as usize
    }

    /// Appends the bits of `other`.
    pub(crate) fn append(&mut self, other: &Self) {
        for &b in &other.bytes {
            self.put(u32::from(b), 8);
        }
        if other.filled > 0 {
            self.put((other.acc & ((1 << other.filled) - 1)) as u32, other.filled);
        }
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        if self.filled > 0 {
            self.bytes.push(self.acc as u8);
        }
        self.bytes
    }
}

/// One coded element of an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// A pixel, ARGB.
    Literal(u32),
    /// A pixel found in the color cache at this index.
    Cache(u16),
    /// A copy of `len` pixels from `code` back, `code` being the distance code
    /// value as written (1..=120 for the 2D neighborhood, distance + 120 otherwise).
    Copy { len: u16, code: u32 },
}

impl Symbol {
    pub(crate) fn pixels(self) -> usize {
        match self {
            Self::Literal(_) | Self::Cache(_) => 1,
            Self::Copy { len, .. } => usize::from(len),
        }
    }
}

/// Prefix code, number of extra bits and their value for `value` (at least 1).
pub(crate) fn prefix(value: u32) -> (usize, u32, u32) {
    let v = value.saturating_sub(1);
    if v < 4 {
        return (v as usize, 0, 0);
    }
    let high = v.ilog2();
    let second = (v >> (high - 1)) & 1;
    let extra = high - 1;
    ((2 * high + second) as usize, extra, v & ((1 << extra) - 1))
}

/// The 2D neighborhood of distance codes 1..=120, as (x, y) back from the
/// current pixel: x pixels to the left on the row y rows up.
const NEIGHBORHOOD: [(i8, i8); 120] = [
    (0, 1),
    (1, 0),
    (1, 1),
    (-1, 1),
    (0, 2),
    (2, 0),
    (1, 2),
    (-1, 2),
    (2, 1),
    (-2, 1),
    (2, 2),
    (-2, 2),
    (0, 3),
    (3, 0),
    (1, 3),
    (-1, 3),
    (3, 1),
    (-3, 1),
    (2, 3),
    (-2, 3),
    (3, 2),
    (-3, 2),
    (0, 4),
    (4, 0),
    (1, 4),
    (-1, 4),
    (4, 1),
    (-4, 1),
    (3, 3),
    (-3, 3),
    (2, 4),
    (-2, 4),
    (4, 2),
    (-4, 2),
    (0, 5),
    (3, 4),
    (-3, 4),
    (4, 3),
    (-4, 3),
    (5, 0),
    (1, 5),
    (-1, 5),
    (5, 1),
    (-5, 1),
    (2, 5),
    (-2, 5),
    (5, 2),
    (-5, 2),
    (4, 4),
    (-4, 4),
    (3, 5),
    (-3, 5),
    (5, 3),
    (-5, 3),
    (0, 6),
    (6, 0),
    (1, 6),
    (-1, 6),
    (6, 1),
    (-6, 1),
    (2, 6),
    (-2, 6),
    (6, 2),
    (-6, 2),
    (4, 5),
    (-4, 5),
    (5, 4),
    (-5, 4),
    (3, 6),
    (-3, 6),
    (6, 3),
    (-6, 3),
    (0, 7),
    (7, 0),
    (1, 7),
    (-1, 7),
    (5, 5),
    (-5, 5),
    (7, 1),
    (-7, 1),
    (4, 6),
    (-4, 6),
    (6, 4),
    (-6, 4),
    (2, 7),
    (-2, 7),
    (7, 2),
    (-7, 2),
    (3, 7),
    (-3, 7),
    (7, 3),
    (-7, 3),
    (5, 6),
    (-5, 6),
    (6, 5),
    (-6, 5),
    (8, 0),
    (4, 7),
    (-4, 7),
    (7, 4),
    (-7, 4),
    (8, 1),
    (8, 2),
    (6, 6),
    (-6, 6),
    (8, 3),
    (5, 7),
    (-5, 7),
    (7, 5),
    (-7, 5),
    (8, 4),
    (6, 7),
    (-6, 7),
    (7, 6),
    (-7, 6),
    (8, 5),
    (7, 7),
    (-7, 7),
    (8, 6),
    (8, 7),
];

/// Maps distances to the codes that write them, for one image width.
pub(crate) struct DistanceCodes {
    /// (distance, smallest code) for the distances the neighborhood reaches.
    near: Vec<(usize, u32)>,
}

impl DistanceCodes {
    pub(crate) fn new(width: usize) -> Self {
        let mut near: Vec<(usize, u32)> = Vec::with_capacity(120);
        for (i, &(x, y)) in NEIGHBORHOOD.iter().enumerate() {
            let d = i64::from(x) + i64::from(y) * i64::try_from(width).unwrap_or(i64::MAX / 8);
            let d = d.max(1) as usize;
            if !near.iter().any(|&(nd, _)| nd == d) {
                near.push((d, i as u32 + 1));
            }
        }
        Self { near }
    }

    /// The code that writes `distance` (at least 1).
    pub(crate) fn code(&self, distance: usize) -> u32 {
        self.near
            .iter()
            .find(|&&(d, _)| d == distance)
            .map_or(distance as u32 + 120, |&(_, code)| code)
    }

    /// The distance a code stands for.
    #[cfg(test)]
    pub(crate) fn distance(width: usize, code: u32) -> usize {
        if code > 120 {
            return code as usize - 120;
        }
        let (x, y) = NEIGHBORHOOD[code as usize - 1];
        (i64::from(x) + i64::from(y) * i64::try_from(width).unwrap_or(0)).max(1) as usize
    }
}

/// Symbol counts of the five alphabets: green with lengths and cache
/// indexes, red, blue, alpha, distance.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Histogram {
    pub(crate) counts: [Vec<u32>; 5],
    /// Extra bits of lengths and distances.
    pub(crate) extra_bits: u64,
}

impl Histogram {
    pub(crate) fn new(cache_bits: u8) -> Self {
        let green = NUM_LITERAL + NUM_LENGTH + cache_size(cache_bits);
        Self {
            counts: [
                vec![0; green],
                vec![0; NUM_LITERAL],
                vec![0; NUM_LITERAL],
                vec![0; NUM_LITERAL],
                vec![0; NUM_DISTANCE],
            ],
            extra_bits: 0,
        }
    }

    pub(crate) fn add(&mut self, symbol: Symbol) {
        match symbol {
            Symbol::Literal(argb) => {
                self.counts[0][((argb >> 8) & 0xff) as usize] += 1;
                self.counts[1][((argb >> 16) & 0xff) as usize] += 1;
                self.counts[2][(argb & 0xff) as usize] += 1;
                self.counts[3][(argb >> 24) as usize] += 1;
            }
            Symbol::Cache(index) => {
                self.counts[0][NUM_LITERAL + NUM_LENGTH + usize::from(index)] += 1;
            }
            Symbol::Copy { len, code } => {
                let (len_prefix, len_extra, _) = prefix(u32::from(len));
                let (dist_prefix, dist_extra, _) = prefix(code);
                self.counts[0][NUM_LITERAL + len_prefix] += 1;
                self.counts[4][dist_prefix] += 1;
                self.extra_bits += u64::from(len_extra + dist_extra);
            }
        }
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        for (a, b) in self.counts.iter_mut().zip(&other.counts) {
            for (x, &y) in a.iter_mut().zip(b) {
                *x += y;
            }
        }
        self.extra_bits += other.extra_bits;
    }

    /// Estimated size in bits of the symbols and their five codes.
    pub(crate) fn cost(&self) -> f64 {
        self.cost_with(1.0)
    }

    /// [`Self::cost`] with the estimate of the codes' headers scaled by
    /// `header`.
    pub(crate) fn cost_with(&self, header: f64) -> f64 {
        self.counts.iter().map(|c| cost_from(c.iter().copied(), header)).sum::<f64>()
            + self.extra_bits as f64
    }

    /// Estimated cost of the merge of `self` and `other`, the headers scaled
    /// by `header`.
    pub(crate) fn merged_cost(&self, other: &Self, header: f64) -> f64 {
        let mut total = (self.extra_bits + other.extra_bits) as f64;
        for (a, b) in self.counts.iter().zip(&other.counts) {
            total += cost_from(a.iter().zip(b).map(|(&x, &y)| x + y), header);
        }
        total
    }
}

pub(crate) const fn cache_size(cache_bits: u8) -> usize {
    if cache_bits == 0 { 0 } else { 1 << cache_bits }
}

/// `n · log2(n)`, 0 for 0.
pub(crate) fn nlog2n(n: u32) -> f64 {
    if n <= 1 {
        return 0.0;
    }
    let n = f64::from(n);
    n * n.log2()
}

/// Shannon entropy of the counts, plus an estimate of the code's header
/// (scaled by `header`): about 4 bits per used symbol, a few per run of
/// unused ones.
fn cost_from(counts: impl Iterator<Item = u32>, header: f64) -> f64 {
    let (mut total, mut sum_nlogn, mut used, mut zero_runs) = (0_u32, 0.0, 0_u32, 0_u32);
    let mut in_zeros = false;
    let mut max = 0_u32;
    for c in counts {
        if c == 0 {
            if !in_zeros {
                zero_runs += 1;
                in_zeros = true;
            }
            continue;
        }
        in_zeros = false;
        total += c;
        used += 1;
        max = max.max(c);
        sum_nlogn += nlog2n(c);
    }
    match used {
        0 | 1 => 8.0,
        2 => f64::from(total) + 20.0,
        _ => {
            let bits = nlog2n(total) - sum_nlogn;
            // A symbol never takes less than one bit when others are used.
            bits.max(f64::from(total - max))
                + header * (3.5 * f64::from(used) + 5.0 * f64::from(zero_runs))
                + 12.0
        }
    }
}

/// A prefix code ready to write symbols with.
#[derive(Debug, Clone)]
pub(crate) struct Code {
    lengths: Vec<u8>,
    codes: Vec<u16>,
    /// One symbol or none: symbols take no bits.
    trivial: bool,
}

impl Code {
    pub(crate) fn new(counts: &[u32]) -> Self {
        let lengths = code_lengths(counts, 15);
        let used = lengths.iter().filter(|&&l| l > 0).count();
        let codes = canonical_codes(&lengths);
        Self { lengths, codes, trivial: used <= 1 }
    }

    pub(crate) fn put(&self, w: &mut BitWriter, symbol: usize) {
        if !self.trivial {
            w.put(u32::from(self.codes[symbol]), u32::from(self.lengths[symbol]));
        }
    }

    /// Bits a symbol takes.
    pub(crate) fn bits(&self, symbol: usize) -> u32 {
        if self.trivial { 0 } else { u32::from(self.lengths[symbol]) }
    }

    /// Writes the code's description.
    pub(crate) fn write_header(&self, w: &mut BitWriter) {
        let used: Vec<usize> = (0..self.lengths.len()).filter(|&s| self.lengths[s] > 0).collect();
        if used.is_empty() {
            // A simple code of one 1-bit symbol, 0.
            w.put(1, 1);
            w.put(0, 1);
            w.put(0, 1);
            w.put(0, 1);
            return;
        }
        if used.len() <= 2 && used.iter().all(|&s| s < 256) {
            w.put(1, 1);
            w.put(used.len() as u32 - 1, 1);
            let first = used[0];
            if first <= 1 {
                w.put(0, 1);
                w.put(first as u32, 1);
            } else {
                w.put(1, 1);
                w.put(first as u32, 8);
            }
            if let Some(&second) = used.get(1) {
                w.put(second as u32, 8);
            }
            return;
        }
        w.put(0, 1);
        write_lengths(w, &self.lengths);
    }
}

/// One code-length token: the symbol (0..=18) and its extra bits.
#[derive(Debug, Clone, Copy)]
struct Token {
    symbol: u8,
    extra_bits: u8,
    extra: u8,
}

/// Run-length tokens for `lengths`, as libwebp makes them: 16 repeats the
/// last nonzero length, 17 and 18 repeat zeros.
fn tokenize(lengths: &[u8]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut prev = 8_u8;
    let mut i = 0;
    while i < lengths.len() {
        let value = lengths[i];
        let mut run = 1;
        while i + run < lengths.len() && lengths[i + run] == value {
            run += 1;
        }
        i += run;
        if value == 0 {
            while run > 0 {
                if run < 3 {
                    for _ in 0..run {
                        tokens.push(Token { symbol: 0, extra_bits: 0, extra: 0 });
                    }
                    run = 0;
                } else if run < 11 {
                    tokens.push(Token { symbol: 17, extra_bits: 3, extra: (run - 3) as u8 });
                    run = 0;
                } else {
                    let n = run.min(138);
                    tokens.push(Token { symbol: 18, extra_bits: 7, extra: (n - 11) as u8 });
                    run -= n;
                }
            }
            continue;
        }
        if value != prev {
            tokens.push(Token { symbol: value, extra_bits: 0, extra: 0 });
            prev = value;
            run -= 1;
        }
        while run > 0 {
            if run < 3 {
                for _ in 0..run {
                    tokens.push(Token { symbol: value, extra_bits: 0, extra: 0 });
                }
                run = 0;
            } else {
                let n = run.min(6);
                tokens.push(Token { symbol: 16, extra_bits: 2, extra: (n - 3) as u8 });
                run -= n;
            }
        }
    }
    tokens
}

/// Bits to write `tokens` with a code-length code made for them, and that code.
fn token_cost(tokens: &[Token]) -> (usize, Vec<u8>) {
    let mut counts = [0_u32; 19];
    for t in tokens {
        counts[usize::from(t.symbol)] += 1;
    }
    let lengths = code_lengths(&counts, 7);
    let trivial = lengths.iter().filter(|&&l| l > 0).count() <= 1;
    let last = CODE_LENGTH_ORDER.iter().rposition(|&s| lengths[s] > 0).unwrap_or(0);
    let num = (last + 1).max(4);
    let mut bits = 4 + 3 * num;
    for t in tokens {
        if !trivial {
            bits += usize::from(lengths[usize::from(t.symbol)]);
        }
        bits += usize::from(t.extra_bits);
    }
    (bits, lengths)
}

/// Writes code lengths of a normal code, trimming trailing zeros where that
/// is shorter.
fn write_lengths(w: &mut BitWriter, lengths: &[u8]) {
    let full = tokenize(lengths);
    let last = lengths.iter().rposition(|&l| l > 0).unwrap_or(0);
    let trimmed = tokenize(&lengths[..=last]);
    let (full_bits, full_code) = token_cost(&full);
    let (mut best, mut code, mut max_symbol) = (full_bits + 1, full_code, None);
    if trimmed.len() >= 2 && trimmed.len() < full.len() {
        let value = trimmed.len() - 2;
        let needed = value.bit_width().max(2) as usize;
        let nbits = needed + (needed & 1);
        let (bits, trimmed_code) = token_cost(&trimmed);
        if bits + 4 + nbits < best {
            best = bits + 4 + nbits;
            code = trimmed_code;
            max_symbol = Some((value, nbits));
        }
    }
    let _ = best;
    let tokens = if max_symbol.is_some() { trimmed } else { full };
    let last = CODE_LENGTH_ORDER.iter().rposition(|&s| code[s] > 0).unwrap_or(0);
    let num = (last + 1).max(4);
    w.put(num as u32 - 4, 4);
    for &s in &CODE_LENGTH_ORDER[..num] {
        w.put(u32::from(code[s]), 3);
    }
    match max_symbol {
        Some((value, nbits)) => {
            w.put(1, 1);
            w.put((nbits as u32 - 2) / 2, 3);
            w.put(value as u32, nbits as u32);
        }
        None => w.put(0, 1),
    }
    let trivial = code.iter().filter(|&&l| l > 0).count() <= 1;
    let codes = canonical_codes(&code);
    for t in tokens {
        if !trivial {
            let s = usize::from(t.symbol);
            w.put(u32::from(codes[s]), u32::from(code[s]));
        }
        if t.extra_bits > 0 {
            w.put(u32::from(t.extra), u32::from(t.extra_bits));
        }
    }
}

/// The five codes of one group.
pub(crate) struct Group {
    codes: [Code; 5],
}

impl Group {
    pub(crate) fn new(histogram: &Histogram) -> Self {
        Self { codes: histogram.counts.each_ref().map(|c| Code::new(c)) }
    }

    pub(crate) fn write_header(&self, w: &mut BitWriter) {
        for code in &self.codes {
            code.write_header(w);
        }
    }

    pub(crate) fn put(&self, w: &mut BitWriter, symbol: Symbol) {
        match symbol {
            Symbol::Literal(argb) => {
                self.codes[0].put(w, ((argb >> 8) & 0xff) as usize);
                self.codes[1].put(w, ((argb >> 16) & 0xff) as usize);
                self.codes[2].put(w, (argb & 0xff) as usize);
                self.codes[3].put(w, (argb >> 24) as usize);
            }
            Symbol::Cache(index) => {
                self.codes[0].put(w, NUM_LITERAL + NUM_LENGTH + usize::from(index));
            }
            Symbol::Copy { len, code } => {
                let (len_prefix, len_extra, len_value) = prefix(u32::from(len));
                self.codes[0].put(w, NUM_LITERAL + len_prefix);
                w.put(len_value, len_extra);
                let (dist_prefix, dist_extra, dist_value) = prefix(code);
                self.codes[4].put(w, dist_prefix);
                w.put(dist_value, dist_extra);
            }
        }
    }

    /// Bits `symbol` takes with these codes.
    #[allow(dead_code)]
    pub(crate) fn bits(&self, symbol: Symbol) -> u32 {
        match symbol {
            Symbol::Literal(argb) => {
                self.codes[0].bits(((argb >> 8) & 0xff) as usize)
                    + self.codes[1].bits(((argb >> 16) & 0xff) as usize)
                    + self.codes[2].bits((argb & 0xff) as usize)
                    + self.codes[3].bits((argb >> 24) as usize)
            }
            Symbol::Cache(index) => {
                self.codes[0].bits(NUM_LITERAL + NUM_LENGTH + usize::from(index))
            }
            Symbol::Copy { len, code } => {
                let (len_prefix, len_extra, _) = prefix(u32::from(len));
                let (dist_prefix, dist_extra, _) = prefix(code);
                self.codes[0].bits(NUM_LITERAL + len_prefix)
                    + len_extra
                    + self.codes[4].bits(dist_prefix)
                    + dist_extra
            }
        }
    }
}

/// How the main image chooses a group per tile.
pub(crate) struct Meta {
    /// Tiles are `1 << bits` pixels square.
    pub(crate) bits: u8,
    /// Group of each tile, row by row.
    pub(crate) tiles: Vec<u16>,
}

/// Writes a coded image: its color cache, its meta codes when `meta` is given
/// (main image only: sub-images must pass `None` and `main = false`), the
/// codes, and the symbols.
pub(crate) fn write_image(
    w: &mut BitWriter,
    width: usize,
    symbols: &[Symbol],
    cache_bits: u8,
    meta: Option<&Meta>,
    main: bool,
) {
    if cache_bits > 0 {
        w.put(1, 1);
        w.put(u32::from(cache_bits), 4);
    } else {
        w.put(0, 1);
    }
    let tile_of = |pos: usize, bits: u8, tiles_w: usize| {
        let (x, y) = (pos % width, pos / width);
        (y >> bits) * tiles_w + (x >> bits)
    };
    match meta {
        Some(meta) if main => {
            w.put(1, 1);
            w.put(u32::from(meta.bits) - 2, 3);
            let tiles_w = width.div_ceil(1 << meta.bits);
            let pixels: Vec<u32> = meta
                .tiles
                .iter()
                .map(|&g| (u32::from(g >> 8) << 16) | (u32::from(g & 0xff) << 8))
                .collect();
            write_sub_image(w, tiles_w, &pixels);
            let groups = usize::from(meta.tiles.iter().copied().max().unwrap_or(0)) + 1;
            let mut histograms = vec![Histogram::new(cache_bits); groups];
            let mut pos = 0;
            for &s in symbols {
                histograms[usize::from(meta.tiles[tile_of(pos, meta.bits, tiles_w)])].add(s);
                pos += s.pixels();
            }
            let groups: Vec<Group> = histograms.iter().map(Group::new).collect();
            for g in &groups {
                g.write_header(w);
            }
            let mut pos = 0;
            for &s in symbols {
                groups[usize::from(meta.tiles[tile_of(pos, meta.bits, tiles_w)])].put(w, s);
                pos += s.pixels();
            }
        }
        _ => {
            if main {
                w.put(0, 1);
            }
            let mut histogram = Histogram::new(cache_bits);
            for &s in symbols {
                histogram.add(s);
            }
            let group = Group::new(&histogram);
            group.write_header(w);
            for &s in symbols {
                group.put(w, s);
            }
        }
    }
}

/// Writes a sub-image (transform data, meta codes, palette) with a quick
/// LZ77 parse and one group of codes.
pub(crate) fn write_sub_image(w: &mut BitWriter, width: usize, pixels: &[u32]) {
    let symbols = super::refs::quick_symbols(pixels, width);
    write_image(w, width, &symbols, 0, None, false);
}

#[cfg(test)]
mod tests {
    use super::{BitWriter, DistanceCodes, prefix, tokenize};

    #[test]
    fn prefix_codes_match_the_specification() {
        // Decoding: offset = (2 + (code & 1)) << extra; value = offset + extra_value + 1.
        for value in 1..100_000_u32 {
            let (code, extra, extra_value) = prefix(value);
            let decoded = if code < 4 {
                code as u32 + 1
            } else {
                let bits = (code as u32 - 2) >> 1;
                assert_eq!(bits, extra);
                ((2 + (code as u32 & 1)) << bits) + extra_value + 1
            };
            assert_eq!(decoded, value);
        }
        assert_eq!(prefix(4096).0, 23);
        assert_eq!(prefix(1_048_576).0, 39);
    }

    #[test]
    fn distance_codes_round_trip() {
        for width in [1, 2, 3, 7, 16, 100] {
            let codes = DistanceCodes::new(width);
            for d in 1..2000 {
                assert_eq!(DistanceCodes::distance(width, codes.code(d)), d, "{width} {d}");
            }
        }
        assert_eq!(DistanceCodes::new(100).code(100), 1);
        assert_eq!(DistanceCodes::new(100).code(1), 2);
    }

    #[test]
    fn tokens_cover_every_length() {
        let lengths =
            [0, 0, 0, 0, 5, 5, 5, 5, 5, 5, 5, 5, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2];
        let mut expanded = Vec::new();
        let mut prev = 8;
        for t in tokenize(&lengths) {
            match t.symbol {
                16 => expanded.extend(std::iter::repeat_n(prev, 3 + usize::from(t.extra))),
                17 => expanded.extend(std::iter::repeat_n(0, 3 + usize::from(t.extra))),
                18 => expanded.extend(std::iter::repeat_n(0, 11 + usize::from(t.extra))),
                v => {
                    expanded.push(v);
                    if v != 0 {
                        prev = v;
                    }
                }
            }
        }
        assert_eq!(expanded, lengths);
    }

    #[test]
    fn writes_bits_lsb_first() {
        let mut w = BitWriter::default();
        w.put(1, 1);
        w.put(0b10, 2);
        w.put(0xabc, 12);
        assert_eq!(w.bit_len(), 15);
        assert_eq!(w.finish(), vec![0b1110_0101, 0b0101_0101]);
    }
}
