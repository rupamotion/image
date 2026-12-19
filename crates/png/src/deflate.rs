//! DEFLATE (RFC 1951) and zlib (RFC 1950) compression.
//!
//! LZ77 with hash chains finds repeats, either with lazy matching (like zlib)
//! or, at [`Level::Best`], with near-optimal parsing: a shortest-path search
//! over every match length under a bit-cost model refined over several passes
//! (as zopfli and libdeflate do). Every block is then written as stored,
//! fixed-Huffman or dynamic-Huffman data, whichever is smallest, with optimal
//! length-limited codes (package-merge).

#![allow(
    clippy::arithmetic_side_effects,
    reason = "positions stay below the input length; lengths and distances below 32 KiB"
)]

use std::sync::Mutex;

use rupamotion_image_core::{Result, buffer};

use crate::huffman::{canonical_codes, code_lengths};
use crate::parallel;

/// How hard to look for repeated data. Higher levels compress better and run slower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Level {
    /// Greedy matching with short hash chains.
    Fast,
    /// Lazy matching, like zlib's default.
    #[default]
    Default,
    /// Lazy matching with long hash chains, like zlib's level 9.
    Max,
    /// Near-optimal parsing with a binary-tree match finder: a few percent
    /// smaller than `Max`, at a few times its cost.
    Best,
    /// Near-optimal parsing that also tries every length of long matches.
    Exhaustive,
}

#[derive(Clone, Copy)]
struct Params {
    max_chain: usize,
    nice_length: usize,
    lazy: bool,
}

impl Level {
    const fn params(self) -> Params {
        match self {
            Self::Fast => Params { max_chain: 16, nice_length: 32, lazy: false },
            Self::Default => Params { max_chain: 256, nice_length: 128, lazy: true },
            Self::Max => Params { max_chain: 4096, nice_length: MAX_MATCH, lazy: true },
            // Optimal levels use `Optimal` settings; these only fill the struct.
            Self::Best | Self::Exhaustive => {
                Params { max_chain: 0, nice_length: MAX_MATCH, lazy: false }
            }
        }
    }
}

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// A 3-byte match this far back costs more than three literals.
const TOO_FAR: usize = 4096;
const HASH_BITS: u32 = 15;
const NONE: usize = usize::MAX;
/// Symbols buffered per block before choosing its encoding.
const BLOCK_TOKENS: usize = 1 << 16;
const END_OF_BLOCK: usize = 256;
/// Input bytes per block with near-optimal parsing.
const OPTIMAL_CHUNK: usize = 1 << 17;
/// Settings for near-optimal parsing.
pub(crate) struct Optimal {
    /// Tree nodes visited per position.
    depth: usize,
    /// Matches longer than this are only tried at full length: shortening a
    /// long match rarely pays, and trying every length makes long runs slow.
    long_match: usize,
    /// Cost-model refinement passes.
    passes: usize,
    /// Bytes before a chunk inserted into its match finder first. A full window
    /// makes chunked output as good as one sequential pass.
    prime: usize,
    /// Start the cost model from a lazy parse instead of the fixed code.
    lazy_seed: bool,
    /// Also parse from literal costs taken from the raw bytes, and keep
    /// whichever parse costs less once split into blocks: models settle on
    /// different parses, and the literal-heavy one often wins with per-block
    /// codes (photographs, dithered palettes).
    raw_seed: bool,
}

impl Optimal {
    const fn for_level(level: Level) -> Option<Self> {
        match level {
            Level::Best => Some(Self {
                depth: 256,
                long_match: 128,
                passes: 5,
                prime: WINDOW - 1,
                lazy_seed: false,
                raw_seed: true,
            }),
            Level::Exhaustive => Some(Self {
                depth: 256,
                long_match: MAX_MATCH,
                passes: 5,
                prime: WINDOW - 1,
                lazy_seed: false,
                raw_seed: true,
            }),
            _ => None,
        }
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] =
    [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// Order in which code-length code lengths are stored (RFC 1951 §3.2.7).
const CODE_LENGTH_ORDER: [usize; 19] =
    [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// Index into `LENGTH_BASE` for a match length of 3..=258.
fn length_code(length: usize) -> usize {
    LENGTH_BASE.partition_point(|&base| usize::from(base) <= length).saturating_sub(1)
}

/// `length << 16` for every match length, to pack backpointers.
#[allow(
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "const evaluation: an out-of-range index fails the build, lengths fit in u32"
)]
const LENGTH_TAGS: [u32; MAX_MATCH + 1] = {
    let mut tags = [0_u32; MAX_MATCH + 1];
    let mut length = 0;
    while length <= MAX_MATCH {
        tags[length] = (length as u32) << 16;
        length += 1;
    }
    tags
};

/// Distance codes for distances 1..=256, indexed by `distance - 1`, and for
/// longer distances by `(distance - 1) >> 7`, as zlib's `_dist_code` table.
#[allow(
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "const evaluation: an out-of-range index fails the build, codes are below 30"
)]
const DIST_CODE_TABLE: [u8; 512] = {
    let mut table = [0_u8; 512];
    let mut code = 0;
    while code < 30 {
        let base = DIST_BASE[code] as usize;
        let span = 1_usize << DIST_EXTRA[code];
        let mut d = base;
        while d < base + span {
            if d <= 256 {
                table[d - 1] = code as u8;
            } else {
                table[256 + ((d - 1) >> 7)] = code as u8;
            }
            d += 1;
        }
        code += 1;
    }
    table
};

/// Index into `DIST_BASE` for a distance of 1..=32768.
fn distance_code(distance: usize) -> usize {
    let index =
        if distance <= 256 { distance.saturating_sub(1) } else { 256 + ((distance - 1) >> 7) };
    usize::from(DIST_CODE_TABLE.get(index).copied().unwrap_or(29))
}

fn table<T: Copy + Default>(values: &[T], index: usize) -> T {
    values.get(index).copied().unwrap_or_default()
}

/// A literal byte (`length == 0`) or a back-reference.
#[derive(Clone, Copy)]
struct Token {
    length: u16,
    value: u16,
}

impl Token {
    fn literal(byte: u8) -> Self {
        Self { length: 0, value: u16::from(byte) }
    }

    fn back_reference(length: usize, distance: usize) -> Self {
        Self {
            length: u16::try_from(length).unwrap_or(0),
            value: u16::try_from(distance).unwrap_or(0),
        }
    }
}

/// Writes bits least-significant first, as DEFLATE requires.
struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl BitWriter {
    fn write(&mut self, value: u32, count: u32) {
        self.acc |= u64::from(value) << self.bits;
        self.bits += count;
        while self.bits >= 8 {
            self.out.push(self.acc.to_le_bytes()[0]);
            self.acc >>= 8;
            self.bits -= 8;
        }
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.write(0, 8 - self.bits);
        }
    }
}

/// Finds earlier occurrences of the data at a position through hash chains.
struct Matcher<'a> {
    data: &'a [u8],
    head: Vec<usize>,
    prev: Vec<usize>,
    shift: u32,
    params: Params,
}

impl<'a> Matcher<'a> {
    fn new(data: &'a [u8], params: Params) -> Self {
        // Tables sized to the input: small inputs (filter trials compress
        // single rows) must not pay for clearing a full-window table.
        let bits = data.len().bit_width().saturating_sub(2).clamp(8, HASH_BITS);
        Self {
            data,
            head: vec![NONE; 1 << bits],
            prev: vec![NONE; data.len().min(WINDOW)],
            shift: 32 - bits,
            params,
        }
    }

    fn hash(&self, pos: usize) -> Option<usize> {
        let [a, b, c] = *self.data.get(pos..pos + 3)? else { return None };
        let key = u32::from_le_bytes([a, b, c, 0]);
        usize::try_from(key.wrapping_mul(0x9E37_79B1) >> self.shift).ok()
    }

    fn insert(&mut self, pos: usize) {
        let slot = pos % self.prev.len().max(1);
        if let Some(h) = self.hash(pos)
            && let (Some(head), Some(prev)) = (self.head.get(h).copied(), self.prev.get_mut(slot))
        {
            *prev = head;
            if let Some(slot) = self.head.get_mut(h) {
                *slot = pos;
            }
        }
    }

    /// The longest earlier match for the data at `pos`, as (length, distance).
    fn longest(&self, pos: usize) -> (usize, usize) {
        let rest = self.data.get(pos..).unwrap_or_default();
        let max_length = rest.len().min(MAX_MATCH);
        if max_length < MIN_MATCH {
            return (0, 0);
        }
        let rest = rest.get(..max_length).unwrap_or_default();
        let Some(h) = self.hash(pos) else { return (0, 0) };
        let mut candidate = self.head.get(h).copied().unwrap_or(NONE);
        let (mut best_length, mut best_distance) = (0, 0);
        let mut chain = self.params.max_chain;
        while candidate != NONE && candidate < pos && pos - candidate <= WINDOW && chain > 0 {
            let earlier = self.data.get(candidate..).unwrap_or_default();
            // Cheap check first: a longer match must agree at the current best length.
            if earlier.get(best_length) == rest.get(best_length) {
                let length = earlier.iter().zip(rest).take_while(|(a, b)| a == b).count();
                if length > best_length {
                    best_length = length;
                    best_distance = pos - candidate;
                    if length >= self.params.nice_length || length == max_length {
                        break;
                    }
                }
            }
            let next = self.prev.get(candidate % self.prev.len().max(1)).copied().unwrap_or(NONE);
            // Older slots get overwritten; a chain must keep going back in time.
            if next == NONE || next >= candidate {
                break;
            }
            candidate = next;
            chain -= 1;
        }
        if best_length < MIN_MATCH || (best_length == MIN_MATCH && best_distance > TOO_FAR) {
            (0, 0)
        } else {
            (best_length, best_distance)
        }
    }
}

/// Length of the common prefix of `a` and `b` from `start`, up to `max`,
/// comparing eight bytes at a time.
fn common_prefix(a: &[u8], b: &[u8], start: usize, max: usize) -> usize {
    let a = a.get(start..max.min(a.len())).unwrap_or_default();
    let b = b.get(start..max.min(b.len())).unwrap_or_default();
    let ((words_a, tail_a), (words_b, tail_b)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut len = start;
    for (x, y) in words_a.iter().zip(words_b) {
        let diff = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if diff != 0 {
            return len + (diff.trailing_zeros() / 8) as usize;
        }
        len += 8;
    }
    len + tail_a.iter().zip(tail_b).take_while(|(x, y)| x == y).count()
}

const TREE_NONE: u32 = u32::MAX;
const HASH4_BITS: u32 = 16;
const HASH3_BITS: u32 = 18;

/// A binary-tree match finder (as in LZMA and libdeflate): previous positions
/// with the same 4-byte hash form a tree ordered by the data that follows them,
/// so the best matches are found in a few comparisons instead of walking a
/// long chain. Each position is inserted as the new root while searching. A
/// separate 3-byte table finds the nearest match of length 3.
///
/// Positions are stored as `u32` offsets from `base`, which keeps the tables
/// small; a finder only ever covers one chunk and the window before it.
struct TreeMatcher<'a> {
    data: &'a [u8],
    base: usize,
    head3: Vec<u32>,
    head4: Vec<u32>,
    /// Left (smaller) and right (greater) child of each position in the window.
    children: Vec<u32>,
    max_depth: usize,
    nice_length: usize,
    /// The longest match at the previous position, as (position, length,
    /// distance): one byte on, the same distance matches one byte shorter, so
    /// that much of the comparison can be skipped in repetitive data.
    previous: (u32, usize, u32),
}

/// Match-finder tables kept for reuse: allocating them and touching their
/// memory for the first time costs more than clearing them, most of all with
/// every core starting finders at once.
static SPARE_TABLES: Mutex<Vec<Vec<u32>>> = Mutex::new(Vec::new());
/// Most tables kept: three per core is enough for every finder running at once.
const SPARE_LIMIT: usize = 3 * 64;

/// A table of `len` empty entries, reused where one is spare.
fn empty_table(len: usize) -> Vec<u32> {
    let spare = SPARE_TABLES.lock().ok().and_then(|mut spare| {
        let at = spare.iter().position(|table| table.capacity() == len)?;
        Some(spare.swap_remove(at))
    });
    let mut table = spare.unwrap_or_default();
    table.clear();
    table.resize(len, TREE_NONE);
    table
}

/// Keeps `table` for reuse.
fn spare_table(table: Vec<u32>) {
    if let Ok(mut spare) = SPARE_TABLES.lock()
        && spare.len() < SPARE_LIMIT
    {
        spare.push(table);
    }
}

impl Drop for TreeMatcher<'_> {
    fn drop(&mut self) {
        for table in [&mut self.head3, &mut self.head4, &mut self.children] {
            spare_table(std::mem::take(table));
        }
    }
}

impl<'a> TreeMatcher<'a> {
    fn new(data: &'a [u8], base: usize, max_depth: usize, nice_length: usize) -> Self {
        Self {
            data,
            base,
            head3: empty_table(1 << HASH3_BITS),
            head4: empty_table(1 << HASH4_BITS),
            children: empty_table(2 * WINDOW),
            max_depth,
            nice_length,
            previous: (TREE_NONE, 0, 0),
        }
    }

    /// Inserts `pos` and appends its matches with increasing lengths, as
    /// (length, distance), lengths capped at `limit`.
    #[allow(
        clippy::indexing_slicing,
        clippy::cast_possible_truncation,
        reason = "len < max_len, the length of both compared slices; table indexes are masked \
                  hashes and child slots below 2 * WINDOW; relative positions fit in u32"
    )]
    fn find_and_insert(&mut self, pos: usize, limit: usize, out: &mut Vec<(u16, u16)>) {
        let max_len = (self.data.len() - pos).min(MAX_MATCH);
        if max_len < MIN_MATCH {
            return;
        }
        let current = &self.data[pos..pos + max_len];
        let rel = (pos - self.base) as u32;
        let in_window = |node: u32| node != TREE_NONE && node < rel && rel - node < WINDOW as u32;
        let mut best = (MIN_MATCH - 1, 0);
        let record = |len: usize, node: u32, best: &mut (usize, u32), out: &mut Vec<(u16, u16)>| {
            if len > best.0 {
                *best = (len, rel - node);
                let capped = len.min(limit);
                if capped >= MIN_MATCH {
                    out.push((capped as u16, (rel - node) as u16));
                }
            }
        };

        // Nearest match of length 3: longer matches come from the tree.
        let three = u32::from_le_bytes([current[0], current[1], current[2], 0]);
        let h3 = (three.wrapping_mul(0x9E37_79B1) >> (32 - HASH3_BITS)) as usize;
        let near = self.head3[h3];
        self.head3[h3] = rel;
        if in_window(near) {
            let earlier = &self.data[self.base + near as usize..];
            if earlier[..3] == current[..3] {
                record(3, near, &mut best, out);
            }
        }
        if max_len < 4 {
            self.previous = (rel, best.0, best.1);
            return;
        }
        let (last, last_len, last_distance) = self.previous;
        let known =
            if last.wrapping_add(1) == rel { last_len.saturating_sub(1).min(max_len) } else { 0 };

        let four = u32::from_le_bytes([current[0], current[1], current[2], current[3]]);
        let h4 = (four.wrapping_mul(0x1E35_A7BD) >> (32 - HASH4_BITS)) as usize;
        let mut node = self.head4[h4];
        self.head4[h4] = rel;
        let root = 2 * (rel as usize % WINDOW);
        // Where the next node smaller (greater) than `current` gets attached.
        let (mut pending_smaller, mut pending_greater) = (root, root + 1);
        let (mut smaller_len, mut greater_len) = (0, 0);
        let mut depth = self.max_depth;
        loop {
            // Distances of a full window are not used, so a slot is never reused while referenced.
            if !in_window(node) || depth == 0 {
                self.children[pending_smaller] = TREE_NONE;
                self.children[pending_greater] = TREE_NONE;
                self.previous = (rel, best.0, best.1);
                return;
            }
            depth -= 1;
            let earlier = &self.data[self.base + node as usize..];
            let mut start = smaller_len.min(greater_len);
            if rel - node == last_distance {
                start = start.max(known);
            }
            let len = common_prefix(earlier, current, start, max_len);
            record(len, node, &mut best, out);
            let slot = 2 * (node as usize % WINDOW);
            if len >= max_len || len >= self.nice_length {
                // As good as `current` for our purposes: `current` takes its place.
                self.children[pending_smaller] = self.children[slot];
                self.children[pending_greater] = self.children[slot + 1];
                self.previous = (rel, best.0, best.1);
                return;
            }
            if earlier[len] < current[len] {
                self.children[pending_smaller] = node;
                pending_smaller = slot + 1;
                node = self.children[slot + 1];
                smaller_len = len;
            } else {
                self.children[pending_greater] = node;
                pending_greater = slot;
                node = self.children[slot];
                greater_len = len;
            }
        }
    }
}

/// Compresses `data` into a zlib stream: header, DEFLATE data, Adler-32.
///
/// # Errors
///
/// [`Error::OutOfMemory`](rupamotion_image_core::Error::OutOfMemory) if the
/// output cannot be allocated.
pub fn zlib(data: &[u8], level: Level) -> Result<Vec<u8>> {
    // Header 0x78 0xDA: 32 KiB window, maximum compression, check bits.
    let mut out = deflate_into(&[0x78, 0xDA], data, level)?;
    out.extend_from_slice(&adler32(data).to_be_bytes());
    Ok(out)
}

/// How to estimate compressed sizes cheaply, to rank alternatives the way the
/// final near-optimal compression would.
pub(crate) struct Estimator {
    optimal: Optimal,
    /// Samples taken, spread evenly over the data. Many small samples
    /// represent an image better than a few large ones: a screenshot's flat
    /// areas and text differ too much for a few samples to weigh fairly.
    samples: usize,
    /// Bytes per sample.
    sample_len: usize,
}

impl Estimator {
    /// For the default effort.
    pub(crate) const QUICK: Self = Self {
        optimal: Optimal {
            depth: 16,
            long_match: 32,
            passes: 1,
            // Less context than the final parse: enough to rank, cheaper to prime.
            prime: WINDOW / 2,
            lazy_seed: true,
            raw_seed: true,
        },
        samples: 24,
        sample_len: 16 * 1024,
    };
    /// For the highest effort: more samples, with full context.
    pub(crate) const THOROUGH: Self = Self {
        optimal: Optimal {
            depth: 16,
            long_match: 32,
            passes: 1,
            prime: WINDOW - 1,
            lazy_seed: true,
            raw_seed: true,
        },
        samples: 32,
        sample_len: 16 * 1024,
    };

    /// Whether an input of `len` bytes is parsed whole rather than sampled.
    pub(crate) const fn covers(&self, len: usize) -> bool {
        let count = if self.samples > 2 { self.samples } else { 2 };
        let sample_len = if self.sample_len > 1 { self.sample_len } else { 1 };
        len <= count.saturating_mul(sample_len)
    }
}

/// Large inputs are sampled at least one byte in this many.
const SAMPLED_SHARE: usize = 16;

/// Approximate compressed sizes of `inputs`, for comparing alternatives:
/// evenly spread samples of each are compressed (each with context before it,
/// as a real compression would see it) and split into blocks as the final
/// compression would, so the cost stays small for large inputs. All samples
/// share the cores.
pub(crate) fn estimate_all(inputs: &[&[u8]], estimator: &Estimator) -> Vec<usize> {
    let (count, len) = (estimator.samples.max(2), estimator.sample_len.max(1));
    let mut samples = Vec::new();
    for (input, data) in inputs.iter().enumerate() {
        let total = data.len();
        if estimator.covers(total) {
            // Small enough to parse whole: one sample, with no window to prime twice.
            samples.push((input, 0, total));
        } else {
            // Large inputs get more samples, to cover at least a fixed share.
            let count = count.max(total / (len * SAMPLED_SHARE));
            let stride = (total - len) / (count - 1);
            samples.extend((0..count).map(|i| (input, i * stride, i * stride + len)));
        }
    }
    let optimal = &estimator.optimal;
    let costs = parallel::map(&samples, |&(input, start, end)| {
        let data = inputs.get(input).copied().unwrap_or_default();
        block_bits(&parse_chunk(data, start, end, optimal))
    });
    // Per input: body bits, header bits, samples, bytes covered.
    let mut sums = vec![(0_u64, 0_u64, 0_u64, 0_u64); inputs.len()];
    for (&(input, start, end), (body, header)) in samples.iter().zip(costs) {
        if let Some(sum) = sums.get_mut(input) {
            sum.0 += body;
            sum.1 += header;
            sum.2 += 1;
            sum.3 += u64::try_from(end - start).unwrap_or(u64::MAX);
        }
    }
    // Scale the coded data to the whole input, so inputs of different lengths
    // compare fairly, and count one block header: scaling every sample's
    // header would let header sizes swamp the data on very compressible input.
    inputs
        .iter()
        .zip(sums)
        .map(|(data, (body, header, count, covered))| {
            let scaled = u128::from(body)
                * u128::from(u64::try_from(data.len()).unwrap_or(u64::MAX))
                / u128::from(covered.max(1));
            let bits = scaled + u128::from(header / count.max(1));
            usize::try_from(bits.div_ceil(8)).unwrap_or(usize::MAX)
        })
        .collect()
}

/// Approximate DEFLATE sizes of candidates that follow the same context, as
/// the brute-force filter strategy needs: the context is matched once, each
/// candidate only over its own bytes. Sizes come from greedy matching and the
/// entropy of the resulting symbols, as building real block codes would cost
/// more than the matching.
pub(crate) struct ContextScorer {
    data: Vec<u8>,
    head: Vec<u32>,
    prev: Vec<u32>,
    context_len: usize,
    /// Symbol counts and extra bits of the context alone.
    counts: Counts,
    /// Head slots a candidate changed, with their earlier values.
    changed: Vec<(usize, u32)>,
}

#[derive(Clone)]
struct Counts {
    literals: [u32; 286],
    distances: [u32; 30],
    extra: u32,
}

impl Counts {
    const EMPTY: Self = Self { literals: [0; 286], distances: [0; 30], extra: 0 };

    fn bits(&self) -> f64 {
        entropy_bits(&self.literals) + entropy_bits(&self.distances) + f64::from(self.extra)
    }
}

const SCORER_HASH_BITS: u32 = 13;
const SCORER_CHAIN: usize = 16;
const SCORER_NICE: usize = 32;
const NO_POS: u32 = u32::MAX;

impl ContextScorer {
    pub(crate) fn new() -> Self {
        Self {
            data: Vec::new(),
            head: vec![NO_POS; 1 << SCORER_HASH_BITS],
            prev: Vec::new(),
            context_len: 0,
            counts: Counts::EMPTY,
            changed: Vec::new(),
        }
    }

    /// Becomes a copy of `other`, reusing this scorer's memory.
    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.data.clone_from(&other.data);
        self.head.clone_from(&other.head);
        self.prev.clone_from(&other.prev);
        self.context_len = other.context_len;
        self.counts.clone_from(&other.counts);
        self.changed.clear();
    }

    /// Starts over with `context` as the data every candidate follows.
    pub(crate) fn set_context(&mut self, context: &[u8]) {
        self.data.clear();
        self.data.extend_from_slice(context);
        self.head.fill(NO_POS);
        self.prev.clear();
        self.prev.resize(context.len(), NO_POS);
        self.context_len = context.len();
        let mut counts = Counts::EMPTY;
        self.parse(0, &mut counts, false);
        self.counts = counts;
    }

    /// Approximate compressed bits of the context followed by `candidate`.
    pub(crate) fn bits_with(&mut self, candidate: &[u8]) -> f64 {
        self.data.truncate(self.context_len);
        self.data.extend_from_slice(candidate);
        self.prev.resize(self.data.len(), NO_POS);
        let mut counts = self.counts.clone();
        self.parse(self.context_len, &mut counts, true);
        // Undo the candidate's insertions so the next one sees only the context.
        for (slot, value) in self.changed.drain(..).rev() {
            if let Some(entry) = self.head.get_mut(slot) {
                *entry = value;
            }
        }
        counts.bits()
    }

    fn hash(&self, pos: usize) -> Option<usize> {
        let [a, b, c] = *self.data.get(pos..pos + 3)? else { return None };
        let key = u32::from_le_bytes([a, b, c, 0]);
        usize::try_from(key.wrapping_mul(0x9E37_79B1) >> (32 - SCORER_HASH_BITS)).ok()
    }

    fn insert(&mut self, pos: usize, undo: bool) {
        let Some(h) = self.hash(pos) else { return };
        let (Some(&old), Ok(at)) = (self.head.get(h), u32::try_from(pos)) else { return };
        if undo {
            self.changed.push((h, old));
        }
        if let Some(prev) = self.prev.get_mut(pos) {
            *prev = old;
        }
        if let Some(slot) = self.head.get_mut(h) {
            *slot = at;
        }
    }

    /// The longest earlier match at `pos`, ending within the data.
    fn longest(&self, pos: usize) -> (usize, usize) {
        let rest = self.data.get(pos..).unwrap_or_default();
        let max_length = rest.len().min(MAX_MATCH);
        let Some(h) = self.hash(pos) else { return (0, 0) };
        let mut candidate = self.head.get(h).copied().unwrap_or(NO_POS);
        let (mut best_length, mut best_distance) = (0, 0);
        for _ in 0..SCORER_CHAIN {
            let Ok(earlier_pos) = usize::try_from(candidate) else { break };
            if candidate == NO_POS || earlier_pos >= pos || pos - earlier_pos > WINDOW - 1 {
                break;
            }
            let earlier = self.data.get(earlier_pos..).unwrap_or_default();
            let length = common_prefix(earlier, rest, 0, max_length);
            if length > best_length {
                (best_length, best_distance) = (length, pos - earlier_pos);
                if length >= SCORER_NICE || length == max_length {
                    break;
                }
            }
            candidate = self.prev.get(earlier_pos).copied().unwrap_or(NO_POS);
        }
        if best_length < MIN_MATCH { (0, 0) } else { (best_length, best_distance) }
    }

    /// Greedy matching from `start` to the end, adding symbols to `counts`.
    fn parse(&mut self, start: usize, counts: &mut Counts, undo: bool) {
        let mut pos = start;
        while let Some(&byte) = self.data.get(pos) {
            let (length, distance) = self.longest(pos);
            self.insert(pos, undo);
            if length >= MIN_MATCH {
                let (l, d) = (length_code(length), distance_code(distance));
                if let Some(count) = counts.literals.get_mut(257 + l) {
                    *count += 1;
                }
                if let Some(count) = counts.distances.get_mut(d) {
                    *count += 1;
                }
                counts.extra +=
                    u32::from(table(&LENGTH_EXTRA, l)) + u32::from(table(&DIST_EXTRA, d));
                for p in pos + 1..pos + length {
                    self.insert(p, undo);
                }
                pos += length;
            } else {
                if let Some(count) = counts.literals.get_mut(usize::from(byte)) {
                    *count += 1;
                }
                pos += 1;
            }
        }
    }
}

/// Bits to code symbols with these counts at their entropy.
fn entropy_bits(counts: &[u32]) -> f64 {
    let total: u32 = counts.iter().sum();
    if total == 0 {
        return 0.0;
    }
    let total = f64::from(total);
    counts
        .iter()
        .filter(|&&count| count > 0)
        .map(|&count| {
            let count = f64::from(count);
            count * (total / count).log2()
        })
        .sum()
}

/// Compresses `data` into a raw DEFLATE stream.
///
/// # Errors
///
/// [`Error::OutOfMemory`](rupamotion_image_core::Error::OutOfMemory) if the
/// output cannot be allocated.
pub fn deflate(data: &[u8], level: Level) -> Result<Vec<u8>> {
    deflate_into(&[], data, level)
}

fn deflate_into(prefix: &[u8], data: &[u8], level: Level) -> Result<Vec<u8>> {
    // Stored blocks bound the output: 5 bytes per 64 KiB block plus a little.
    let bound = data.len() + data.len() / 8192 + 64 + prefix.len();
    let mut out = buffer::try_with_capacity(bound)?;
    out.extend_from_slice(prefix);
    let mut writer = BitWriter { out, acc: 0, bits: 0 };
    let mut tokens = Vec::new();
    tokens
        .try_reserve_exact(BLOCK_TOKENS.min(data.len()) + 2)
        .map_err(|_| rupamotion_image_core::Error::OutOfMemory)?;

    if let Some(optimal) = Optimal::for_level(level) {
        deflate_optimal(&mut writer, data, &optimal);
        writer.align();
        return Ok(writer.out);
    }
    Ok(deflate_hashed(writer, tokens, data, level.params()))
}

/// DEFLATE through hash chains: greedy or lazy matching.
fn deflate_hashed(
    mut writer: BitWriter,
    mut tokens: Vec<Token>,
    data: &[u8],
    params: Params,
) -> Vec<u8> {
    let mut matcher = Matcher::new(data, params);
    let lazy = matcher.params.lazy;
    let nice = matcher.params.nice_length;
    let (mut block_start, mut covered) = (0, 0);
    let (mut pos, mut prev_length, mut prev_distance, mut pending) = (0, 0, 0, false);

    while pos < data.len() {
        let (length, distance) =
            if lazy && prev_length >= nice { (0, 0) } else { matcher.longest(pos) };
        matcher.insert(pos);

        if !lazy {
            if length >= MIN_MATCH {
                tokens.push(Token::back_reference(length, distance));
                for p in pos + 1..pos + length {
                    matcher.insert(p);
                }
                pos += length;
                covered += length;
            } else {
                tokens.push(Token::literal(data.get(pos).copied().unwrap_or(0)));
                pos += 1;
                covered += 1;
            }
        } else if prev_length >= MIN_MATCH && length <= prev_length {
            // The match found one byte earlier is at least as good: take it.
            tokens.push(Token::back_reference(prev_length, prev_distance));
            let end = pos - 1 + prev_length;
            for p in pos + 1..end {
                matcher.insert(p);
            }
            covered += prev_length;
            pos = end;
            pending = false;
            prev_length = 0;
        } else {
            if pending {
                tokens.push(Token::literal(data.get(pos - 1).copied().unwrap_or(0)));
                covered += 1;
            }
            pending = true;
            prev_length = length;
            prev_distance = distance;
            pos += 1;
        }

        if tokens.len() >= BLOCK_TOKENS {
            write_block(
                &mut writer,
                &tokens,
                data.get(block_start..covered).unwrap_or_default(),
                false,
            );
            tokens.clear();
            block_start = covered;
        }
    }
    if pending {
        tokens.push(Token::literal(data.get(pos - 1).copied().unwrap_or(0)));
        covered += 1;
    }
    write_block(&mut writer, &tokens, data.get(block_start..covered).unwrap_or_default(), true);
    writer.align();
    writer.out
}

struct CodeTables {
    lit_lengths: Vec<u8>,
    lit_codes: Vec<u16>,
    dist_lengths: Vec<u8>,
    dist_codes: Vec<u16>,
}

impl CodeTables {
    fn new(lit_lengths: Vec<u8>, dist_lengths: Vec<u8>) -> Self {
        Self {
            lit_codes: canonical_codes(&lit_lengths),
            dist_codes: canonical_codes(&dist_lengths),
            lit_lengths,
            dist_lengths,
        }
    }

    fn fixed() -> Self {
        Self::new(FIXED_LIT_LENGTHS.to_vec(), FIXED_DIST_LENGTHS.to_vec())
    }
}

/// Code lengths of the fixed Huffman code (RFC 1951 §3.2.6).
#[allow(clippy::indexing_slicing, reason = "evaluated at compile time, which checks the bounds")]
const FIXED_LIT_LENGTHS: [u8; 288] = {
    let mut lengths = [8; 288];
    let mut symbol = 144;
    while symbol < 280 {
        lengths[symbol] = if symbol < 256 { 9 } else { 7 };
        symbol += 1;
    }
    lengths
};
const FIXED_DIST_LENGTHS: [u8; 30] = [5; 30];

/// Bits symbols with these frequencies take under these code lengths,
/// excluding any block header.
fn data_bits(
    lit_lengths: &[u8],
    dist_lengths: &[u8],
    lit_freqs: &[u32],
    dist_freqs: &[u32],
) -> u64 {
    let mut bits = 0;
    for (symbol, &freq) in lit_freqs.iter().enumerate() {
        let extra = symbol.checked_sub(257).map_or(0, |code| table(&LENGTH_EXTRA, code));
        bits += u64::from(freq) * u64::from(table(lit_lengths, symbol) + extra);
    }
    for (code, &freq) in dist_freqs.iter().enumerate() {
        bits += u64::from(freq) * u64::from(table(dist_lengths, code) + table(&DIST_EXTRA, code));
    }
    bits
}

/// A block's size in each form, in bits.
struct BlockSizes {
    /// With its own dynamic code, header included.
    dynamic: u64,
    /// The dynamic form's coded symbols alone.
    dynamic_data: u64,
    /// With the fixed code.
    fixed: u64,
}

/// The sizes `plan_from_frequencies` finds, without building the codes:
/// cheap enough to price every way of splitting a stream into blocks.
fn block_sizes(lit_freqs: &[u32; 286], dist_freqs: &[u32; 30]) -> BlockSizes {
    let mut lit_for_tree = *lit_freqs;
    let mut dist_for_tree = *dist_freqs;
    at_least_two(&mut lit_for_tree);
    at_least_two(&mut dist_for_tree);
    let lit_lengths = code_lengths(&lit_for_tree, 15);
    let dist_lengths = code_lengths(&dist_for_tree, 15);
    let lit_count = lit_lengths.iter().rposition(|&l| l > 0).map_or(257, |i| (i + 1).max(257));
    let dist_count = dist_lengths.iter().rposition(|&l| l > 0).map_or(1, |i| i + 1);
    let mut all_lengths = [0_u8; 286 + 30];
    let lit_part = lit_lengths.get(..lit_count).unwrap_or_default();
    let dist_part = dist_lengths.get(..dist_count).unwrap_or_default();
    for (dst, &src) in all_lengths.iter_mut().zip(lit_part.iter().chain(dist_part)) {
        *dst = src;
    }
    let mut cl_freqs = [0_u32; 19];
    run_lengths(all_lengths.get(..lit_count + dist_count).unwrap_or_default(), |symbol, _| {
        if let Some(f) = cl_freqs.get_mut(usize::from(symbol)) {
            *f += 1;
        }
    });
    let cl_lengths = code_lengths(&cl_freqs, 7);
    let cl_count = CODE_LENGTH_ORDER
        .iter()
        .rposition(|&s| table(&cl_lengths, s) > 0)
        .map_or(4, |i| (i + 1).max(4));
    let symbols: u64 = (0_u8..19)
        .zip(&cl_freqs)
        .map(|(symbol, &freq)| {
            u64::from(freq)
                * (u64::from(table(&cl_lengths, usize::from(symbol)))
                    + u64::from(code_length_extra_bits(symbol)))
        })
        .sum();
    let header_bits = 5 + 5 + 4 + 3 * cl_count as u64 + symbols;
    let dynamic_data = data_bits(&lit_lengths, &dist_lengths, lit_freqs, dist_freqs);
    let fixed_data = data_bits(&FIXED_LIT_LENGTHS, &FIXED_DIST_LENGTHS, lit_freqs, dist_freqs);
    BlockSizes { dynamic: 3 + header_bits + dynamic_data, dynamic_data, fixed: 3 + fixed_data }
}

/// Code-length symbols for a dynamic header: (symbol, extra bits value).
fn run_length_encode(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    run_lengths(lengths, |symbol, extra| out.push((symbol, extra)));
    out
}

/// Passes each code-length symbol of a dynamic header, with its extra bits
/// value, to `emit`.
fn run_lengths(lengths: &[u8], mut emit: impl FnMut(u8, u8)) {
    let mut i = 0;
    while let Some(&value) = lengths.get(i) {
        let run = lengths.get(i..).unwrap_or_default().iter().take_while(|&&l| l == value).count();
        let mut left = run;
        if value == 0 {
            while left >= 11 {
                let n = left.min(138);
                emit(18, u8::try_from(n - 11).unwrap_or(0));
                left -= n;
            }
            if left >= 3 {
                emit(17, u8::try_from(left - 3).unwrap_or(0));
                left = 0;
            }
        } else {
            emit(value, 0);
            left -= 1;
            while left >= 3 {
                let n = left.min(6);
                emit(16, u8::try_from(n - 3).unwrap_or(0));
                left -= n;
            }
        }
        for _ in 0..left {
            emit(value, 0);
        }
        i += run;
    }
}

const fn code_length_extra_bits(symbol: u8) -> u32 {
    match symbol {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

/// Gives a second symbol a use when fewer than two are used, as zlib does:
/// some decoders reject a code with a single symbol.
fn at_least_two(freqs: &mut [u32]) {
    let used = freqs.iter().filter(|&&f| f > 0).count();
    for freq in freqs.iter_mut().filter(|f| **f == 0).take(2_usize.saturating_sub(used)) {
        *freq = 1;
    }
}

/// Everything needed to write a block's tokens with a dynamic or fixed code.
struct BlockPlan {
    dynamic: CodeTables,
    lit_count: usize,
    dist_count: usize,
    header_symbols: Vec<(u8, u8)>,
    cl_lengths: Vec<u8>,
    cl_codes: Vec<u16>,
    cl_count: usize,
    dynamic_bits: u64,
    fixed_bits: u64,
}

fn frequencies(tokens: &[Token]) -> ([u32; 286], [u32; 30]) {
    let mut lit_freqs = [0_u32; 286];
    let mut dist_freqs = [0_u32; 30];
    for token in tokens {
        if token.length == 0 {
            if let Some(f) = lit_freqs.get_mut(usize::from(token.value)) {
                *f += 1;
            }
        } else {
            if let Some(f) = lit_freqs.get_mut(257 + length_code(usize::from(token.length))) {
                *f += 1;
            }
            if let Some(f) = dist_freqs.get_mut(distance_code(usize::from(token.value))) {
                *f += 1;
            }
        }
    }
    if let Some(f) = lit_freqs.get_mut(END_OF_BLOCK) {
        *f = 1;
    }
    (lit_freqs, dist_freqs)
}

fn plan_block(tokens: &[Token]) -> BlockPlan {
    let (lit_freqs, dist_freqs) = frequencies(tokens);
    plan_from_frequencies(&lit_freqs, &dist_freqs)
}

fn plan_from_frequencies(lit_freqs: &[u32; 286], dist_freqs: &[u32; 30]) -> BlockPlan {
    let (lit_freqs, dist_freqs) = (*lit_freqs, *dist_freqs);

    // Dynamic code: tree and its header.
    let mut lit_for_tree = lit_freqs;
    let mut dist_for_tree = dist_freqs;
    at_least_two(&mut lit_for_tree);
    at_least_two(&mut dist_for_tree);
    let dynamic =
        CodeTables::new(code_lengths(&lit_for_tree, 15), code_lengths(&dist_for_tree, 15));
    let lit_count =
        dynamic.lit_lengths.iter().rposition(|&l| l > 0).map_or(257, |i| (i + 1).max(257));
    let dist_count = dynamic.dist_lengths.iter().rposition(|&l| l > 0).map_or(1, |i| i + 1);
    let mut all_lengths = dynamic.lit_lengths.get(..lit_count).unwrap_or_default().to_vec();
    all_lengths.extend_from_slice(dynamic.dist_lengths.get(..dist_count).unwrap_or_default());
    let header_symbols = run_length_encode(&all_lengths);
    let mut cl_freqs = [0_u32; 19];
    for &(symbol, _) in &header_symbols {
        if let Some(f) = cl_freqs.get_mut(usize::from(symbol)) {
            *f += 1;
        }
    }
    let cl_lengths = code_lengths(&cl_freqs, 7);
    let cl_codes = canonical_codes(&cl_lengths);
    let cl_count = CODE_LENGTH_ORDER
        .iter()
        .rposition(|&s| table(&cl_lengths, s) > 0)
        .map_or(4, |i| (i + 1).max(4));
    let sizes = block_sizes(&lit_freqs, &dist_freqs);
    BlockPlan {
        dynamic,
        lit_count,
        dist_count,
        header_symbols,
        cl_lengths,
        cl_codes,
        cl_count,
        dynamic_bits: sizes.dynamic,
        fixed_bits: sizes.fixed,
    }
}

fn write_block(writer: &mut BitWriter, tokens: &[Token], raw: &[u8], last: bool) {
    let BlockPlan {
        dynamic,
        lit_count,
        dist_count,
        header_symbols,
        cl_lengths,
        cl_codes,
        cl_count,
        dynamic_bits,
        fixed_bits,
    } = plan_block(tokens);
    // Stored: header, alignment and LEN/NLEN per 64 KiB chunk, then raw bytes.
    let chunks = raw.len().div_ceil(65535).max(1) as u64;
    let stored_bits = chunks * (3 + 7 + 32) + 8 * raw.len() as u64;

    if stored_bits <= dynamic_bits.min(fixed_bits) {
        write_stored(writer, raw, last);
    } else if fixed_bits <= dynamic_bits {
        writer.write(u32::from(last), 1);
        writer.write(1, 2);
        write_tokens(writer, tokens, &CodeTables::fixed());
    } else {
        writer.write(u32::from(last), 1);
        writer.write(2, 2);
        writer.write(u32::try_from(lit_count - 257).unwrap_or(0), 5);
        writer.write(u32::try_from(dist_count - 1).unwrap_or(0), 5);
        writer.write(u32::try_from(cl_count - 4).unwrap_or(0), 4);
        for &symbol in CODE_LENGTH_ORDER.iter().take(cl_count) {
            writer.write(u32::from(table(&cl_lengths, symbol)), 3);
        }
        for &(symbol, extra) in &header_symbols {
            let s = usize::from(symbol);
            writer.write(u32::from(table(&cl_codes, s)), u32::from(table(&cl_lengths, s)));
            writer.write(u32::from(extra), code_length_extra_bits(symbol));
        }
        write_tokens(writer, tokens, &dynamic);
    }
}

/// Bit costs the shortest-path search uses for each choice.
#[derive(Clone)]
struct Costs {
    literal: [f32; 256],
    /// Indexed by match length 0..=258 (only 3.. are used); includes extra bits.
    length: [f32; MAX_MATCH + 1],
    /// Indexed by distance code; includes extra bits.
    distance: [f32; 30],
}

impl Costs {
    /// Costs under the fixed Huffman code: a neutral first guess.
    fn fixed() -> Self {
        let mut costs =
            Self { literal: [8.0; 256], length: [0.0; MAX_MATCH + 1], distance: [5.0; 30] };
        for cost in costs.literal.iter_mut().skip(144) {
            *cost = 9.0;
        }
        for (length, cost) in costs.length.iter_mut().enumerate().skip(MIN_MATCH) {
            let code = length_code(length);
            let symbol_bits = if code < 23 { 7.0 } else { 8.0 };
            *cost = symbol_bits + f32::from(table(&LENGTH_EXTRA, code));
        }
        for (code, cost) in costs.distance.iter_mut().enumerate() {
            *cost += f32::from(table(&DIST_EXTRA, code));
        }
        costs
    }

    /// Literals priced by how often each byte occurs in `raw`, matches as under
    /// the fixed code: a start that favors literals, which pays off when
    /// blocks get their own codes (as libdeflate starts its parses).
    #[allow(clippy::cast_precision_loss, reason = "byte counts, used for estimates")]
    fn from_raw(raw: &[u8]) -> Self {
        let mut counts = [0_u32; 256];
        for &b in raw {
            if let Some(c) = counts.get_mut(usize::from(b)) {
                *c += 1;
            }
        }
        let total = raw.len().max(1) as f32;
        let mut costs = Self::fixed();
        for (cost, &count) in costs.literal.iter_mut().zip(&counts) {
            *cost = if count == 0 { total.log2() + 1.0 } else { (total / count as f32).log2() };
        }
        costs
    }

    /// Costs from the symbol statistics of a parse: about `log2(total / count)` bits each.
    #[allow(clippy::cast_precision_loss, reason = "symbol counts, used for estimates")]
    fn from_tokens(tokens: &[Token]) -> Self {
        let (lit_freqs, dist_freqs) = frequencies(tokens);
        let bits = |count: u32, total: f32| {
            if count == 0 { total.max(1.0).log2() + 1.0 } else { (total / count as f32).log2() }
        };
        let lit_total = lit_freqs.iter().map(|&c| c as f32).sum::<f32>();
        let dist_total = dist_freqs.iter().map(|&c| c as f32).sum::<f32>();
        let mut costs =
            Self { literal: [0.0; 256], length: [0.0; MAX_MATCH + 1], distance: [0.0; 30] };
        for (cost, &count) in costs.literal.iter_mut().zip(&lit_freqs) {
            *cost = bits(count, lit_total);
        }
        for (length, cost) in costs.length.iter_mut().enumerate().skip(MIN_MATCH) {
            let code = length_code(length);
            *cost = bits(table(&lit_freqs, 257 + code), lit_total)
                + f32::from(table(&LENGTH_EXTRA, code));
        }
        for (code, cost) in costs.distance.iter_mut().enumerate() {
            *cost =
                bits(table(&dist_freqs, code), dist_total) + f32::from(table(&DIST_EXTRA, code));
        }
        costs
    }
}

/// Lowers `cost[k]` to `base + length_cost[k]` where that is cheaper, noting
/// how in `step`. Written in fixed-width lanes so it compiles to SIMD.
#[allow(clippy::indexing_slicing, reason = "k < LANES, the length of every lane array")]
fn relax(
    cost: &mut [f32],
    step: &mut [u32],
    length_cost: &[f32],
    tags: &[u32],
    base: f32,
    tag: u32,
) {
    const LANES: usize = 8;
    let (cost_lanes, cost_tail) = cost.as_chunks_mut::<LANES>();
    let (step_lanes, step_tail) = step.as_chunks_mut::<LANES>();
    let (length_lanes, length_tail) = length_cost.as_chunks::<LANES>();
    let (tag_lanes, tag_tail) = tags.as_chunks::<LANES>();
    let lanes = cost_lanes.iter_mut().zip(step_lanes).zip(length_lanes.iter().zip(tag_lanes));
    for ((cost, step), (length_cost, tags)) in lanes {
        // Unconditional stores of a minimum and a masked blend: a conditional
        // store would keep the compiler from vectorizing.
        let mut mask = [0_u32; LANES];
        for k in 0..LANES {
            let total = base + length_cost[k];
            mask[k] = u32::from(total < cost[k]).wrapping_neg();
            cost[k] = total.min(cost[k]);
        }
        for k in 0..LANES {
            step[k] = (step[k] & !mask[k]) | ((tags[k] | tag) & mask[k]);
        }
    }
    let tail = cost_tail.iter_mut().zip(step_tail).zip(length_tail.iter().zip(tag_tail));
    for ((cost, step), (&length_cost, &length_tag)) in tail {
        let total = base + length_cost;
        let better = total < *cost;
        *cost = if better { total } else { *cost };
        *step = if better { length_tag | tag } else { *step };
    }
}

/// The cheapest sequence of literals and matches covering `block`, where
/// `matches[offsets[i]..offsets[i + 1]]` are the matches found at byte `i`.
#[allow(
    clippy::indexing_slicing,
    reason = "arrays hold block.len() + 1 entries, i < block.len() and i + length <= block.len()"
)]
fn shortest_path(
    block: &[u8],
    offsets: &[usize],
    matches: &[(u16, u16)],
    costs: &Costs,
    long_match: usize,
) -> Vec<Token> {
    let n = block.len();
    let mut cost = vec![f32::INFINITY; n + 1];
    // How each position was reached: (length << 16) | distance; length 1 is a literal.
    let mut step = vec![0_u32; n + 1];
    cost[0] = 0.0;
    for i in 0..n {
        let here = cost[i];
        let literal = here + costs.literal[usize::from(block[i])];
        if literal < cost[i + 1] {
            cost[i + 1] = literal;
            step[i + 1] = 1 << 16;
        }
        let mut shorter = MIN_MATCH - 1;
        for &(length, distance) in &matches[offsets[i]..offsets[i + 1]] {
            let length = usize::from(length).min(n - i);
            let base = here + costs.distance[distance_code(usize::from(distance))];
            let tag = u32::from(distance);
            // Every length up to `long_match`. Branch-free selects let the
            // compiler vectorize this loop, the hottest in the encoder.
            let (lo, hi) = (shorter + 1, length.min(long_match));
            if lo <= hi {
                relax(
                    &mut cost[i + lo..=i + hi],
                    &mut step[i + lo..=i + hi],
                    &costs.length[lo..=hi],
                    &LENGTH_TAGS[lo..=hi],
                    base,
                    tag,
                );
            }
            // Longer matches only at full length.
            if length > long_match && length > shorter {
                let total = base + costs.length[length];
                if total < cost[i + length] {
                    cost[i + length] = total;
                    step[i + length] = LENGTH_TAGS[length] | tag;
                }
            }
            shorter = shorter.max(length);
        }
    }
    let mut tokens = Vec::new();
    let mut i = n;
    while i > 0 {
        let length = (step[i] >> 16) as usize;
        if length <= 1 {
            tokens.push(Token::literal(block[i - 1]));
            i -= 1;
        } else {
            tokens.push(Token::back_reference(length, (step[i] & 0xFFFF) as usize));
            i -= length;
        }
    }
    tokens.reverse();
    tokens
}

/// Tokens per segment: the finest grain at which blocks are split.
const SEGMENT_TOKENS: usize = 1024;
/// Chunks parsed per batch: bounds memory for very large inputs.
const BATCH_CHUNKS: usize = 64;

/// Symbol counts of some tokens, with the input bytes they cover.
#[derive(Clone, Copy)]
struct Histogram {
    literals: [u32; 286],
    distances: [u32; 30],
    raw_len: usize,
}

impl Histogram {
    const EMPTY: Self = Self { literals: [0; 286], distances: [0; 30], raw_len: 0 };

    fn of(tokens: &[Token]) -> Self {
        let (literals, distances) = frequencies(tokens);
        let raw_len =
            tokens.iter().map(|t| if t.length == 0 { 1 } else { usize::from(t.length) }).sum();
        // `frequencies` counts the end-of-block symbol; blocks add it themselves.
        let mut histogram = Self { literals, distances, raw_len };
        if let Some(eob) = histogram.literals.get_mut(END_OF_BLOCK) {
            *eob = 0;
        }
        histogram
    }

    fn plus(&self, other: &Self) -> Self {
        let mut sum = *self;
        for (a, b) in sum.literals.iter_mut().zip(&other.literals) {
            *a += b;
        }
        for (a, b) in sum.distances.iter_mut().zip(&other.distances) {
            *a += b;
        }
        sum.raw_len += other.raw_len;
        sum
    }

    fn minus(&self, other: &Self) -> Self {
        let mut difference = *self;
        for (a, b) in difference.literals.iter_mut().zip(&other.literals) {
            *a -= b;
        }
        for (a, b) in difference.distances.iter_mut().zip(&other.distances) {
            *a -= b;
        }
        difference.raw_len -= other.raw_len;
        difference
    }

    /// Bits of a block with these symbols, in its cheapest form.
    fn cost(&self) -> u64 {
        let mut literals = self.literals;
        if let Some(eob) = literals.get_mut(END_OF_BLOCK) {
            *eob = 1;
        }
        let sizes = block_sizes(&literals, &self.distances);
        let chunks = self.raw_len.div_ceil(65535).max(1) as u64;
        let stored = chunks * (3 + 7 + 32) + 8 * self.raw_len as u64;
        sizes.dynamic.min(sizes.fixed).min(stored)
    }
}

/// Bits a block of `tokens` costs in its best form.
fn block_cost(tokens: &[Token]) -> u64 {
    Histogram::of(tokens).cost()
}

/// Costs of token ranges, by (first segment, end segment): splitting a range
/// prices most of the ranges its halves will price again.
type CostMemo = std::collections::HashMap<(usize, usize), u64>;

/// The histogram of segments `a..b`, from prefix sums of segment histograms.
fn range_histogram(prefix: &[Histogram], a: usize, b: usize) -> Histogram {
    match (prefix.get(b), prefix.get(a)) {
        (Some(end), Some(start)) => end.minus(start),
        _ => Histogram::EMPTY,
    }
}

/// The cost of segments `a..b` as one block.
fn range_cost(prefix: &[Histogram], memo: &mut CostMemo, a: usize, b: usize) -> u64 {
    *memo.entry((a, b)).or_insert_with(|| range_histogram(prefix, a, b).cost())
}

/// Splits `prefix[lo..=hi]` (prefix sums of segment histograms) at the point
/// that lowers the cost most, recursively, and appends block ends to `ends`.
fn split_blocks(
    prefix: &[Histogram],
    memo: &mut CostMemo,
    lo: usize,
    hi: usize,
    ends: &mut Vec<usize>,
) {
    let whole = range_cost(prefix, memo, lo, hi);
    let best = (lo + 1..hi)
        .map(|mid| (range_cost(prefix, memo, lo, mid) + range_cost(prefix, memo, mid, hi), mid))
        .min();
    match best {
        Some((cost, mid)) if cost < whole => {
            split_blocks(prefix, memo, lo, mid, ends);
            split_blocks(prefix, memo, mid, hi, ends);
        }
        _ => ends.push(hi),
    }
}

/// Tokens split into blocks where new Huffman codes pay for their headers.
struct Split {
    /// Each block's tokens and symbol counts, in order.
    blocks: Vec<(Vec<Token>, Histogram)>,
    /// Bits of all blocks, each in its cheapest form.
    bits: u64,
}

/// Splits `tokens` where new Huffman codes pay for their headers (as zopfli
/// does): top-down, at segment borders.
fn split_tokens(tokens: &[Token], segment: usize) -> Split {
    let segment = segment.max(1);
    let segments: Vec<&[Token]> = tokens.chunks(segment).collect();
    let mut prefix = vec![Histogram::EMPTY];
    for part in &segments {
        let next = prefix.last().map_or(Histogram::EMPTY, |p| p.plus(&Histogram::of(part)));
        prefix.push(next);
    }
    let mut memo = CostMemo::new();
    let mut ends = Vec::new();
    split_blocks(&prefix, &mut memo, 0, segments.len(), &mut ends);
    let mut blocks = Vec::new();
    let mut bits = 0;
    let mut lo = 0;
    for hi in ends {
        let first = lo * segment;
        let last = (hi * segment).min(tokens.len());
        bits += range_cost(&prefix, &mut memo, lo, hi);
        let histogram = range_histogram(&prefix, lo, hi);
        blocks.push((tokens.get(first..last).unwrap_or_default().to_vec(), histogram));
        lo = hi;
    }
    Split { blocks, bits }
}

/// A block about to be written: its tokens, symbol counts and input range.
struct Pending {
    tokens: Vec<Token>,
    histogram: Histogram,
    start: usize,
}

/// Near-optimal parsing. Chunks are parsed on all cores: each starts its
/// match finder with the window before it, so matches still reach back across
/// chunk borders, and the output does not depend on the number of threads.
/// Each chunk's tokens are then split top-down where a new Huffman code pays
/// for its header (as zopfli does), and blocks across chunk borders are merged
/// when one code serves both better.
fn deflate_optimal(writer: &mut BitWriter, data: &[u8], optimal: &Optimal) {
    if data.is_empty() {
        write_block(writer, &[], &[], true);
        return;
    }
    let chunks: Vec<(usize, usize)> = (0..data.len())
        .step_by(OPTIMAL_CHUNK)
        .map(|start| (start, (start + OPTIMAL_CHUNK).min(data.len())))
        .collect();
    let mut open: Option<Pending> = None;
    for batch in chunks.chunks(BATCH_CHUNKS) {
        let parsed = parallel::map(batch, |&(start, end)| {
            (start, parse_chunk(data, start, end, optimal).blocks)
        });
        for (chunk_start, blocks) in parsed {
            let mut pos = chunk_start;
            for (tokens, histogram) in blocks {
                let next = Pending { tokens, histogram, start: pos };
                pos += histogram.raw_len;
                open = Some(match open.take() {
                    None => next,
                    Some(mut current) => {
                        let joined = current.histogram.plus(&next.histogram);
                        if joined.cost() <= current.histogram.cost() + next.histogram.cost() {
                            current.tokens.extend_from_slice(&next.tokens);
                            current.histogram = joined;
                            current
                        } else {
                            let end = current.start + current.histogram.raw_len;
                            let raw = data.get(current.start..end).unwrap_or_default();
                            write_block(writer, &current.tokens, raw, false);
                            next
                        }
                    }
                });
            }
        }
    }
    if let Some(last) = open {
        let end = last.start + last.histogram.raw_len;
        write_block(writer, &last.tokens, data.get(last.start..end).unwrap_or_default(), true);
    }
}

/// The longest match recorded at `i`, capped at the block end.
fn longest_at(block: &[u8], offsets: &[usize], matches: &[(u16, u16)], i: usize) -> (usize, u16) {
    offsets
        .get(i)
        .zip(offsets.get(i + 1))
        .and_then(|(&a, &b)| matches.get(a..b))
        .and_then(<[_]>::last)
        .map_or((0, 0), |&(length, distance)| (usize::from(length).min(block.len() - i), distance))
}

/// Lazy matching over the recorded matches: a cheap parse whose size ranks
/// alternatives almost as the optimal parse would, without its cost.
fn lazy_parse(block: &[u8], offsets: &[usize], matches: &[(u16, u16)]) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(&byte) = block.get(i) {
        let (length, distance) = longest_at(block, offsets, matches, i);
        let (next, _) = longest_at(block, offsets, matches, i + 1);
        if length >= MIN_MATCH && next <= length {
            tokens.push(Token::back_reference(length, usize::from(distance)));
            i += length;
        } else {
            tokens.push(Token::literal(byte));
            i += 1;
        }
    }
    tokens
}

/// Near-optimal tokens for one chunk, split into blocks.
fn parse_chunk(data: &[u8], start: usize, end: usize, optimal: &Optimal) -> Split {
    let base = start.saturating_sub(optimal.prime.min(WINDOW - 1));
    let mut finder = TreeMatcher::new(data, base, optimal.depth, MAX_MATCH);
    let mut matches = Vec::new();
    // Prime the tree with the window before the chunk; a limit of 0 records nothing.
    for pos in base..start {
        finder.find_and_insert(pos, 0, &mut matches);
    }
    let mut offsets = Vec::with_capacity(end - start + 1);
    for pos in start..end {
        offsets.push(matches.len());
        finder.find_and_insert(pos, end - pos, &mut matches);
    }
    offsets.push(matches.len());

    let block = data.get(start..end).unwrap_or_default();
    if optimal.passes == 0 {
        return split_tokens(&lazy_parse(block, &offsets, &matches), SEGMENT_TOKENS);
    }
    let first = if optimal.lazy_seed {
        Costs::from_tokens(&lazy_parse(block, &offsets, &matches))
    } else {
        Costs::fixed()
    };
    let refine = |seed: &Costs| {
        let mut costs = seed.clone();
        let mut best: Option<(u64, Vec<Token>)> = None;
        for _ in 0..optimal.passes {
            let tokens = shortest_path(block, &offsets, &matches, &costs, optimal.long_match);
            let bits = block_cost(&tokens);
            costs = Costs::from_tokens(&tokens);
            if best.as_ref().is_none_or(|(smallest, _)| bits < *smallest) {
                best = Some((bits, tokens));
            } else {
                // Converged: another pass from a model that did not help rarely does.
                break;
            }
        }
        split_tokens(&best.map_or_else(Vec::new, |(_, tokens)| tokens), SEGMENT_TOKENS)
    };
    // Parses can settle on different models: with `raw_seed`, a second parse
    // starts from the raw byte statistics, on an idle core where there is
    // one, and the cheaper one as the blocks will be written wins.
    let seeds = if optimal.raw_seed { vec![first, Costs::from_raw(block)] } else { vec![first] };
    let mut splits = parallel::map(&seeds, refine).into_iter();
    let split = splits.next().unwrap_or(Split { blocks: Vec::new(), bits: 0 });
    match splits.next() {
        Some(other) if other.bits < split.bits => other,
        _ => split,
    }
}

/// Bits of a parse split into blocks as the final compression splits it, as
/// (coded data, one block header): a stream whose statistics change along the
/// way (rows filtered different ways, say) is far cheaper in several blocks
/// than one code could make it.
fn block_bits(split: &Split) -> (u64, u64) {
    let (mut body, mut first_header) = (0, None);
    for (_, histogram) in &split.blocks {
        let (data, header) = histogram_bits(histogram);
        // Headers after the first are paid for as data: they grow with it.
        body += data;
        match first_header {
            None => first_header = Some(header),
            Some(_) => body += header,
        }
    }
    (body, first_header.unwrap_or(0))
}

/// Bits of a block with these symbols, the cheapest of stored, fixed and
/// dynamic, split into (coded data, block header).
fn histogram_bits(histogram: &Histogram) -> (u64, u64) {
    let mut literals = histogram.literals;
    if let Some(eob) = literals.get_mut(END_OF_BLOCK) {
        *eob = 1;
    }
    let sizes = block_sizes(&literals, &histogram.distances);
    let chunks = histogram.raw_len.div_ceil(65535).max(1) as u64;
    let stored = chunks * (3 + 7 + 32) + 8 * histogram.raw_len as u64;
    if stored <= sizes.dynamic.min(sizes.fixed) {
        (stored, 0)
    } else if sizes.fixed <= sizes.dynamic {
        (sizes.fixed, 0)
    } else {
        (sizes.dynamic_data, sizes.dynamic - sizes.dynamic_data)
    }
}

fn write_tokens(writer: &mut BitWriter, tokens: &[Token], codes: &CodeTables) {
    let put = |writer: &mut BitWriter, codes: &[u16], lengths: &[u8], symbol: usize| {
        writer.write(u32::from(table(codes, symbol)), u32::from(table(lengths, symbol)));
    };
    for token in tokens {
        if token.length == 0 {
            put(writer, &codes.lit_codes, &codes.lit_lengths, usize::from(token.value));
            continue;
        }
        let length = usize::from(token.length);
        let lcode = length_code(length);
        put(writer, &codes.lit_codes, &codes.lit_lengths, 257 + lcode);
        let extra = length - usize::from(table(&LENGTH_BASE, lcode));
        writer.write(u32::try_from(extra).unwrap_or(0), u32::from(table(&LENGTH_EXTRA, lcode)));

        let distance = usize::from(token.value);
        let dcode = distance_code(distance);
        put(writer, &codes.dist_codes, &codes.dist_lengths, dcode);
        let extra = distance - usize::from(table(&DIST_BASE, dcode));
        writer.write(u32::try_from(extra).unwrap_or(0), u32::from(table(&DIST_EXTRA, dcode)));
    }
    put(writer, &codes.lit_codes, &codes.lit_lengths, END_OF_BLOCK);
}

fn write_stored(writer: &mut BitWriter, raw: &[u8], last: bool) {
    let mut chunks = raw.chunks(65535).peekable();
    if chunks.peek().is_none() {
        // An empty block still needs a header.
        writer.write(u32::from(last), 1);
        writer.write(0, 2);
        writer.align();
        writer.out.extend_from_slice(&[0, 0, 0xFF, 0xFF]);
        return;
    }
    while let Some(chunk) = chunks.next() {
        let final_chunk = last && chunks.peek().is_none();
        writer.write(u32::from(final_chunk), 1);
        writer.write(0, 2);
        writer.align();
        let len = u16::try_from(chunk.len()).unwrap_or(u16::MAX);
        writer.out.extend_from_slice(&len.to_le_bytes());
        writer.out.extend_from_slice(&(!len).to_le_bytes());
        writer.out.extend_from_slice(chunk);
    }
}

/// Adler-32 checksum (RFC 1950).
pub(crate) fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    // 5552 is the most bytes summed before `b` could overflow a u32.
    let (mut a, mut b) = (1_u32, 0_u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::large_stack_arrays)]
mod tests {
    use super::{Level, adler32, deflate, distance_code, length_code, zlib};

    fn inflate(compressed: &[u8]) -> Vec<u8> {
        miniz_oxide::inflate::decompress_to_vec(compressed).expect("valid DEFLATE stream")
    }

    fn inputs() -> Vec<Vec<u8>> {
        let mut rng = 0x1234_5678_9ABC_DEF1_u64;
        let mut random = |n: usize| -> Vec<u8> {
            (0..n)
                .map(|_| {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    rng as u8
                })
                .collect()
        };
        let text = b"the quick brown fox jumps over the lazy dog; ".repeat(400);
        let mut mixed = random(5000);
        mixed.extend(vec![7; 3000]);
        mixed.extend(random(100).repeat(40));
        vec![
            Vec::new(),
            vec![42],
            vec![0; 1 << 20],
            text,
            random(100_000),
            mixed,
            (0..=255).cycle().take(70_000).collect(),
            // Repeats exactly 32 KiB back, the largest distance.
            random(32 * 1024).repeat(3),
        ]
    }

    #[test]
    fn round_trips_through_an_independent_decoder() {
        for level in [Level::Fast, Level::Default, Level::Max, Level::Best, Level::Exhaustive] {
            for input in inputs() {
                let compressed = deflate(&input, level).unwrap();
                assert_eq!(inflate(&compressed), input, "{level:?}, {} bytes", input.len());
            }
        }
    }

    #[test]
    fn compresses_repetitive_data_and_bounds_random_data() {
        let zeros = deflate(&[0; 1 << 20], Level::Default).unwrap();
        assert!(zeros.len() < 2_000, "{}", zeros.len());
        let random = &inputs()[4];
        let compressed = deflate(random, Level::Max).unwrap();
        assert!(compressed.len() <= random.len() + 16, "stored blocks cap the size");
    }

    #[test]
    fn writes_valid_zlib() {
        let data = b"hello hello hello hello".to_vec();
        let stream = zlib(&data, Level::Max).unwrap();
        assert_eq!(&stream[..2], &[0x78, 0xDA]);
        assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&stream).unwrap(), data);
    }

    #[test]
    fn computes_adler32() {
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        let big = vec![0xFF; 100_000];
        let reference = {
            let (mut a, mut b) = (1_u64, 0_u64);
            for &x in &big {
                a = (a + u64::from(x)) % 65521;
                b = (b + a) % 65521;
            }
            ((b << 16) | a) as u32
        };
        assert_eq!(adler32(&big), reference);
    }

    #[test]
    fn maps_lengths_and_distances_to_codes() {
        assert_eq!(length_code(3), 0);
        assert_eq!(length_code(10), 7);
        assert_eq!(length_code(11), 8);
        assert_eq!(length_code(12), 8);
        assert_eq!(length_code(257), 27);
        assert_eq!(length_code(258), 28);
        assert_eq!(distance_code(1), 0);
        assert_eq!(distance_code(4), 3);
        assert_eq!(distance_code(5), 4);
        assert_eq!(distance_code(6), 4);
        assert_eq!(distance_code(32768), 29);
    }
}
