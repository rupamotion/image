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

use std::ops::Range;
use std::sync::OnceLock;

use rupamotion_image_core::{Error, Result};

use super::refs::{Coding, quick_steps};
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

    /// Makes room for `bits` more, so that writing them cannot run out of
    /// memory.
    pub(crate) fn reserve(&mut self, bits: usize) -> Result<()> {
        self.bytes.try_reserve_exact(bits / 8 + 8).map_err(|_| Error::OutOfMemory)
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
    /// Smallest code of the neighborhood for each distance it reaches, 0 for
    /// those it does not.
    near: Vec<u8>,
}

impl DistanceCodes {
    pub(crate) fn new(width: usize) -> Self {
        // The neighborhood reaches 7 rows up and 8 pixels to the left.
        let mut near = vec![0; 7 * width + 9];
        for (&(x, y), code) in NEIGHBORHOOD.iter().zip(1..) {
            let distance = (y as usize * width).saturating_add_signed(isize::from(x)).max(1);
            if near[distance] == 0 {
                near[distance] = code;
            }
        }
        Self { near }
    }

    /// The code that writes `distance` (at least 1).
    pub(crate) fn code(&self, distance: usize) -> u32 {
        match self.near.get(distance) {
            Some(&code) if code > 0 => u32::from(code),
            _ => distance as u32 + 120,
        }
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
    /// The alphabets one after another, each at the next multiple of 64, so
    /// that clustering can work on 64 symbols at a time.
    counts: Vec<u32>,
    /// Symbols of the green alphabet.
    green: usize,
    /// Extra bits of lengths and distances.
    pub(crate) extra_bits: u64,
}

impl Histogram {
    pub(crate) fn new(cache_bits: u8) -> Self {
        let green = NUM_LITERAL + NUM_LENGTH + cache_size(cache_bits);
        let len = green.next_multiple_of(64) + 3 * NUM_LITERAL + 64;
        Self { counts: vec![0; len], green, extra_bits: 0 }
    }

    /// Where each alphabet is in the counts.
    pub(crate) fn ranges(&self) -> [Range<usize>; 5] {
        let red = self.green.next_multiple_of(64);
        let (blue, alpha) = (red + NUM_LITERAL, red + 2 * NUM_LITERAL);
        let distance = alpha + NUM_LITERAL;
        [0..self.green, red..blue, blue..alpha, alpha..distance, distance..distance + NUM_DISTANCE]
    }

    /// The counts of each alphabet.
    pub(crate) fn alphabets(&self) -> [&[u32]; 5] {
        self.ranges().map(|range| &self.counts[range])
    }

    /// The counts of all alphabets, placed as [`Self::ranges`] tells.
    pub(crate) fn counts(&self) -> &[u32] {
        &self.counts
    }

    pub(crate) fn counts_mut(&mut self) -> &mut [u32] {
        &mut self.counts
    }

    pub(crate) fn add(&mut self, symbol: Symbol) {
        let [_, red, blue, alpha, distance] = self.ranges().map(|range| range.start);
        match symbol {
            Symbol::Literal(argb) => {
                self.counts[((argb >> 8) & 0xff) as usize] += 1;
                self.counts[red + ((argb >> 16) & 0xff) as usize] += 1;
                self.counts[blue + (argb & 0xff) as usize] += 1;
                self.counts[alpha + (argb >> 24) as usize] += 1;
            }
            Symbol::Cache(index) => {
                self.counts[NUM_LITERAL + NUM_LENGTH + usize::from(index)] += 1;
            }
            Symbol::Copy { len, code } => {
                let (len_prefix, len_extra, _) = prefix(u32::from(len));
                let (dist_prefix, dist_extra, _) = prefix(code);
                self.counts[NUM_LITERAL + len_prefix] += 1;
                self.counts[distance + dist_prefix] += 1;
                self.extra_bits += u64::from(len_extra + dist_extra);
            }
        }
    }

    /// Estimated size in bits of the symbols and their five codes.
    pub(crate) fn cost(&self) -> f64 {
        let mut cost = Cost::default();
        for counts in self.alphabets() {
            cost.add(AlphabetStats::of(counts).cost());
        }
        cost.with_header(1.0) + self.extra_bits as f64
    }
}

pub(crate) const fn cache_size(cache_bits: u8) -> usize {
    if cache_bits == 0 { 0 } else { 1 << cache_bits }
}

/// `n · log2(n)`, 0 for 0.
pub(crate) fn nlog2n(n: u32) -> f64 {
    // Most counts are small, and this decides the time of clustering.
    static SMALL: OnceLock<Vec<f64>> = OnceLock::new();
    let exact = |n: u32| if n <= 1 { 0.0 } else { f64::from(n) * f64::from(n).log2() };
    let small = SMALL.get_or_init(|| (0..4096).map(exact).collect());
    small.get(n as usize).copied().unwrap_or_else(|| exact(n))
}

/// Estimated bits of coded symbols: of the symbols themselves, and of the
/// descriptions of their codes.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Cost {
    symbols: f64,
    header: f64,
}

impl Cost {
    /// `bits` bits of symbols.
    pub(crate) const fn symbols(bits: f64) -> Self {
        Self { symbols: bits, header: 0.0 }
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.symbols += other.symbols;
        self.header += other.header;
    }

    /// The total with the estimate of the headers scaled by `weight`.
    pub(crate) fn with_header(self, weight: f64) -> f64 {
        self.symbols + weight * self.header
    }
}

/// What the cost of one alphabet is estimated from.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct AlphabetStats {
    /// Sum of the counts.
    pub(crate) total: u32,
    pub(crate) max: u32,
    /// Symbols used.
    pub(crate) used: u32,
    /// Runs of unused symbols.
    pub(crate) zero_runs: u32,
    /// Sum of [`nlog2n`] of the counts.
    pub(crate) sum_nlogn: f64,
}

impl AlphabetStats {
    pub(crate) fn of(counts: &[u32]) -> Self {
        let mut stats = Self::default();
        let mut in_zeros = false;
        for &count in counts {
            if count == 0 {
                stats.zero_runs += u32::from(!in_zeros);
                in_zeros = true;
                continue;
            }
            in_zeros = false;
            stats.total += count;
            stats.max = stats.max.max(count);
            stats.used += 1;
            stats.sum_nlogn += nlog2n(count);
        }
        stats
    }

    /// The Shannon entropy of the counts, and for the code about 4 bits per
    /// used symbol and a few per run of unused ones.
    pub(crate) fn cost(&self) -> Cost {
        match self.used {
            0 | 1 => Cost { symbols: 8.0, header: 0.0 },
            2 => Cost { symbols: f64::from(self.total) + 20.0, header: 0.0 },
            _ => {
                let bits = nlog2n(self.total) - self.sum_nlogn;
                Cost {
                    // A symbol never takes less than one bit when others are used.
                    symbols: bits.max(f64::from(self.total - self.max)) + 12.0,
                    header: 3.5 * f64::from(self.used) + 5.0 * f64::from(self.zero_runs),
                }
            }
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

    /// Bits that symbols used `counts` times take.
    fn body_bits(&self, counts: &[u32]) -> usize {
        if self.trivial {
            return 0;
        }
        self.lengths.iter().zip(counts).map(|(&l, &c)| usize::from(l) * c as usize).sum()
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
    let (mut code, mut max_symbol) = (full_code, None);
    if trimmed.len() >= 2 && trimmed.len() < full.len() {
        let value = trimmed.len() - 2;
        let needed = value.bit_width().max(2) as usize;
        let nbits = needed + (needed & 1);
        let (bits, trimmed_code) = token_cost(&trimmed);
        if bits + 4 + nbits < full_bits + 1 {
            code = trimmed_code;
            max_symbol = Some((value, nbits));
        }
    }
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
        Self { codes: histogram.alphabets().map(Code::new) }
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

    /// Bits that the symbols of `histogram` take with these codes.
    fn body_bits(&self, histogram: &Histogram) -> usize {
        let symbols = self.codes.iter().zip(histogram.alphabets());
        symbols.map(|(code, counts)| code.body_bits(counts)).sum::<usize>()
            + histogram.extra_bits as usize
    }
}

/// How the main image chooses a group per tile.
pub(crate) struct Meta {
    /// Tiles are `1 << bits` pixels square.
    pub(crate) bits: u8,
    /// Group of each tile, row by row.
    pub(crate) tiles: Vec<u16>,
}

impl Meta {
    /// The group of the pixel at (`x`, `y`) of an image `width` pixels wide.
    pub(crate) fn group(&self, x: usize, y: usize, width: usize) -> usize {
        let tiles_w = width.div_ceil(1 << self.bits);
        usize::from(self.tiles[(y >> self.bits) * tiles_w + (x >> self.bits)])
    }

    pub(crate) fn groups(&self) -> usize {
        usize::from(self.tiles.iter().copied().max().unwrap_or(0)) + 1
    }
}

impl Coding<'_> {
    /// The statistics of each group of `meta`.
    pub(crate) fn group_histograms(&self, meta: &Meta) -> Vec<Histogram> {
        let mut histograms = vec![Histogram::new(self.cache_bits); meta.groups()];
        for (at, symbol) in self.symbols() {
            histograms[meta.group(at % self.width, at / self.width, self.width)].add(symbol);
        }
        histograms
    }
}

/// Writes what comes before an image's symbols: the color cache, for the
/// main image the meta codes, and the codes, which it returns.
fn write_head(
    w: &mut BitWriter,
    width: usize,
    cache_bits: u8,
    meta: Option<&Meta>,
    main: bool,
    histograms: &[Histogram],
) -> Result<Vec<Group>> {
    if cache_bits > 0 {
        w.put(1, 1);
        w.put(u32::from(cache_bits), 4);
    } else {
        w.put(0, 1);
    }
    if main {
        w.put(u32::from(meta.is_some()), 1);
    }
    if let Some(meta) = meta {
        w.put(u32::from(meta.bits) - 2, 3);
        let pixels: Vec<u32> = meta
            .tiles
            .iter()
            .map(|&g| (u32::from(g >> 8) << 16) | (u32::from(g & 0xff) << 8))
            .collect();
        write_sub_image(w, width.div_ceil(1 << meta.bits), &pixels)?;
    }
    let groups: Vec<Group> = histograms.iter().map(Group::new).collect();
    for group in &groups {
        group.write_header(w);
    }
    Ok(groups)
}

/// The exact size in bits of the main image [`write_main_image`] writes, from
/// the statistics of each group (one without `meta`).
pub(crate) fn main_image_bits(
    width: usize,
    cache_bits: u8,
    meta: Option<&Meta>,
    histograms: &[Histogram],
) -> Result<usize> {
    let mut w = BitWriter::default();
    let groups = write_head(&mut w, width, cache_bits, meta, true, histograms)?;
    let body = groups.iter().zip(histograms).map(|(g, h)| g.body_bits(h));
    Ok(w.bit_len() + body.sum::<usize>())
}

/// Writes the main image: its color cache, meta codes when `meta` is given,
/// codes and symbols. `w` must have room for them.
pub(crate) fn write_main_image(
    w: &mut BitWriter,
    coding: &Coding<'_>,
    meta: Option<&Meta>,
) -> Result<()> {
    let histograms = match meta {
        Some(meta) => coding.group_histograms(meta),
        None => vec![coding.histogram()],
    };
    let width = coding.width;
    let groups = write_head(w, width, coding.cache_bits, meta, true, &histograms)?;
    for (at, symbol) in coding.symbols() {
        let group = meta.map_or(0, |meta| meta.group(at % width, at / width, width));
        groups[group].put(w, symbol);
    }
    Ok(())
}

/// Writes a sub-image (transform data, meta codes, palette) with a quick
/// LZ77 parse and one group of codes.
pub(crate) fn write_sub_image(w: &mut BitWriter, width: usize, pixels: &[u32]) -> Result<()> {
    let codes = DistanceCodes::new(width);
    let steps = quick_steps(pixels, width, &codes)?;
    let coding = Coding { argb: pixels, width, codes: &codes, steps: &steps, cache_bits: 0 };
    let histogram = coding.histogram();
    let groups = write_head(w, width, 0, None, false, std::slice::from_ref(&histogram))?;
    for group in &groups {
        w.reserve(group.body_bits(&histogram))?;
        for (_, symbol) in coding.symbols() {
            group.put(w, symbol);
        }
    }
    Ok(())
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
