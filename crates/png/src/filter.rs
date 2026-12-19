//! PNG scanline filters (RFC 2083 §6) and strategies for choosing them.

use rupamotion_image_core::{Effort, Result, buffer};

use crate::{deflate, parallel};

/// How to choose each row's filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strategy {
    /// The same filter type for every row.
    Fixed(u8),
    /// Per row, the filter with the smallest sum of absolute signed bytes (libpng's heuristic).
    MinSum,
    /// Per row, the filter whose bytes have the lowest Shannon entropy.
    Entropy,
    /// Per row, the filter with the fewest distinct byte pairs.
    Bigrams,
    /// Per row, the filter whose byte pairs have the lowest Shannon entropy.
    BigEnt,
    /// Per row, the filter that actually compresses smallest after the
    /// previous rows. Slow; can settle early on one filter for the whole image.
    Brute,
    /// Starts from `BigEnt`'s choices, then per row takes the filter with
    /// which the row and its neighbors (the rows before as chosen, the rows
    /// after as `BigEnt` chose) actually compress smallest. Seeing the rows
    /// after keeps it from settling on a filter that only suits the top of
    /// the image. Slow.
    Refine,
}

/// Previous filtered rows the brute-force strategy compresses each candidate with.
const BRUTE_CONTEXT_ROWS: usize = 4;
/// Rows before and after each row that `Refine` compresses it with, and at
/// most how many bytes before it (half as many after it), for wide images.
const REFINE_BEFORE: usize = 3;
const REFINE_AFTER: usize = 2;
const REFINE_BYTES: usize = 16 * 1024;
/// Largest filtered stream `Refine` handles in one go, and how many rows
/// before each band of a larger one it refines first, to warm up.
const REFINE_WHOLE: usize = 2 << 20;
const REFINE_WARM_UP: usize = 8;

/// Strategies to try, in order of how often they win.
pub(crate) fn strategies(low_depth_or_indexed: bool, effort: Effort) -> Vec<Strategy> {
    use Strategy::{BigEnt, Bigrams, Brute, Entropy, Fixed, MinSum, Refine};
    match (effort, low_depth_or_indexed) {
        (Effort::Fast, true) => vec![Fixed(0)],
        (Effort::Fast, false) => vec![MinSum],
        (Effort::Default, true) => vec![Fixed(0), MinSum, Entropy, BigEnt, Refine],
        (Effort::Default, false) => {
            let mut cheap = vec![MinSum, Entropy, Bigrams, BigEnt, Refine];
            cheap.extend((0..5).map(Fixed));
            cheap
        }
        _ => {
            let mut all = vec![MinSum, Entropy, Bigrams, BigEnt, Brute, Refine];
            all.extend((0..5).map(Fixed));
            all
        }
    }
}

#[allow(clippy::arithmetic_side_effects, reason = "i16 arithmetic on bytes cannot overflow")]
fn paeth(left: u8, up: u8, up_left: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(up), i16::from(up_left));
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        up_left
    }
}

/// Filters `row` with filter type `kind` into `out`.
fn filter_row(kind: u8, row: &[u8], prev: &[u8], distance: usize, out: &mut [u8]) {
    let zeros = std::iter::repeat_n(&0_u8, distance);
    let lefts = zeros.clone().chain(row.iter());
    let up_lefts = zeros.chain(prev.iter());
    let neighbors = row.iter().zip(prev).zip(lefts.zip(up_lefts));
    for (dst, ((&x, &up), (&left, &up_left))) in out.iter_mut().zip(neighbors) {
        *dst = match kind {
            1 => x.wrapping_sub(left),
            2 => x.wrapping_sub(up),
            3 => x.wrapping_sub(left.midpoint(up)),
            4 => x.wrapping_sub(paeth(left, up, up_left)),
            _ => x,
        };
    }
}

fn min_sum_score(bytes: &[u8]) -> u64 {
    bytes.iter().map(|&b| u64::from(b.cast_signed().unsigned_abs())).sum()
}

/// Lower means more predictable bytes: `-Σ c·log2(c)` over the byte histogram.
#[allow(clippy::cast_precision_loss, reason = "a heuristic score")]
fn entropy_score(bytes: &[u8]) -> f64 {
    let mut counts = [0_u32; 256];
    for &b in bytes {
        if let Some(c) = counts.get_mut(usize::from(b)) {
            *c = c.saturating_add(1);
        }
    }
    -counts.iter().filter(|&&c| c > 0).map(|&c| f64::from(c) * f64::from(c).log2()).sum::<f64>()
}

/// Reusable buffers for scoring rows.
struct Scratch {
    /// One bit per byte pair (65 536 pairs).
    seen: Vec<u64>,
    /// A count per byte pair.
    counts: Vec<u32>,
    touched: Vec<u16>,
    /// Recent filtered rows, with their filter bytes, for the brute-force strategy.
    context: Vec<u8>,
    trial: Vec<u8>,
    scorer: deflate::ContextScorer,
}

impl Scratch {
    fn new() -> Result<Self> {
        let mut seen = Vec::new();
        seen.try_reserve_exact(1024).map_err(|_| rupamotion_image_core::Error::OutOfMemory)?;
        seen.resize(1024, 0);
        let mut counts = Vec::new();
        counts.try_reserve_exact(65536).map_err(|_| rupamotion_image_core::Error::OutOfMemory)?;
        counts.resize(65536, 0);
        Ok(Self {
            seen,
            counts,
            touched: Vec::new(),
            context: Vec::new(),
            trial: Vec::new(),
            scorer: deflate::ContextScorer::new(),
        })
    }

    fn distinct_pairs(&mut self, bytes: &[u8]) -> f64 {
        self.seen.fill(0);
        let mut distinct = 0_u32;
        for pair in bytes.windows(2) {
            let index = pair_index(pair);
            if let Some(word) = self.seen.get_mut(index / 64) {
                let bit = 1_u64 << (index % 64);
                if *word & bit == 0 {
                    *word |= bit;
                    distinct = distinct.saturating_add(1);
                }
            }
        }
        f64::from(distinct)
    }

    fn pair_entropy(&mut self, bytes: &[u8]) -> f64 {
        for pair in bytes.windows(2) {
            let index = pair_index(pair);
            if let Some(count) = self.counts.get_mut(index) {
                if *count == 0 {
                    self.touched.push(u16::try_from(index).unwrap_or(0));
                }
                *count = count.saturating_add(1);
            }
        }
        let mut score = 0.0;
        for &index in &self.touched {
            if let Some(count) = self.counts.get_mut(usize::from(index)) {
                let c = f64::from(*count);
                score -= c * c.log2();
                *count = 0;
            }
        }
        self.touched.clear();
        score
    }

    /// Compressed size of the recent rows followed by this candidate row.
    fn compressed_after_context(&mut self, kind: u8, bytes: &[u8]) -> f64 {
        self.trial.clear();
        self.trial.push(kind);
        self.trial.extend_from_slice(bytes);
        self.scorer.bits_with(&self.trial)
    }

    fn remember(&mut self, kind: u8, bytes: &[u8], row_len: usize) {
        self.context.push(kind);
        self.context.extend_from_slice(bytes);
        let keep = BRUTE_CONTEXT_ROWS.saturating_mul(row_len.saturating_add(1));
        let excess = self.context.len().saturating_sub(keep);
        self.context.drain(..excess);
        self.scorer.set_context(&self.context);
    }
}

fn pair_index(pair: &[u8]) -> usize {
    match *pair {
        [a, b] => usize::from(u16::from_be_bytes([a, b])),
        _ => 0,
    }
}

/// Every row filtered with each of the five filter types, computed once so
/// that many strategies can choose among them without filtering again.
pub(crate) struct AllFilters {
    row_len: usize,
    rows: usize,
    by_type: Vec<Vec<u8>>,
}

/// One row's `Refine` candidates: the context before the row, matched once,
/// and the five ways to filter it, each followed by the rows after it.
struct Candidates {
    scorer: deflate::ContextScorer,
    trials: Vec<Vec<u8>>,
    /// Counts rows, so threads know when their copy of the context is stale.
    generation: u64,
}

impl AllFilters {
    pub(crate) fn new(raw: &[u8], row_len: usize, distance: usize) -> Result<Self> {
        let rows = raw.len().checked_div(row_len).unwrap_or(0);
        // One filter type per core: rows only depend on the raw row above.
        let by_type = parallel::map(&[0_u8, 1, 2, 3, 4], |&kind| {
            let mut filtered = buffer::try_zeroed(raw.len())?;
            let zero_row = buffer::try_zeroed(row_len)?;
            let mut prev: &[u8] = &zero_row;
            let rows_in = raw.chunks_exact(row_len.max(1));
            for (row, dst) in rows_in.zip(filtered.chunks_exact_mut(row_len.max(1))) {
                filter_row(kind, row, prev, distance, dst);
                prev = row;
            }
            Ok(filtered)
        });
        let by_type = by_type.into_iter().collect::<Result<Vec<_>>>()?;
        Ok(Self { row_len, rows, by_type })
    }

    fn row(&self, kind: u8, r: usize) -> &[u8] {
        let at = r.saturating_mul(self.row_len);
        self.by_type
            .get(usize::from(kind))
            .and_then(|f| f.get(at..at.saturating_add(self.row_len)))
            .unwrap_or_default()
    }

    /// The filter type `strategy` picks for each row.
    pub(crate) fn choose(&self, strategy: Strategy) -> Result<Vec<u8>> {
        match strategy {
            Strategy::Fixed(kind) => return Ok(vec![kind; self.rows]),
            Strategy::Refine => return self.refine(),
            _ => {}
        }
        let mut scratch = Scratch::new()?;
        let mut choices = Vec::with_capacity(self.rows);
        for r in 0..self.rows {
            let mut best = (f64::MAX, 0_u8);
            for kind in 0..5_u8 {
                let candidate = self.row(kind, r);
                #[allow(clippy::cast_precision_loss, reason = "a sum used as a score")]
                let score = match strategy {
                    Strategy::MinSum => min_sum_score(candidate) as f64,
                    Strategy::Bigrams => scratch.distinct_pairs(candidate),
                    Strategy::BigEnt => scratch.pair_entropy(candidate),
                    Strategy::Brute => scratch.compressed_after_context(kind, candidate),
                    _ => entropy_score(candidate),
                };
                if score < best.0 {
                    best = (score, kind);
                }
            }
            if strategy == Strategy::Brute {
                scratch.remember(best.1, self.row(best.1, r), self.row_len);
            }
            choices.push(best.1);
        }
        Ok(choices)
    }

    /// `Refine`'s choices: see [`Strategy::Refine`].
    fn refine(&self) -> Result<Vec<u8>> {
        Ok(self.refine_from(&self.choose(Strategy::BigEnt)?))
    }

    /// `Refine`'s choices, starting from `BigEnt`'s (`base`). Large images
    /// are refined in bands on all cores, each band warmed up on a few rows
    /// before it. Smaller ones are refined in one go, which is slightly
    /// better: other trials keep the cores busy meanwhile. Bands depend only
    /// on the image size, so the result does not depend on the number of cores.
    pub(crate) fn refine_from(&self, base: &[u8]) -> Vec<u8> {
        let stream = self.rows.saturating_mul(self.row_len.saturating_add(1));
        let band = if stream <= REFINE_WHOLE { self.rows.max(1) } else { self.rows.div_ceil(8) };
        let starts: Vec<usize> = (0..self.rows).step_by(band.max(1)).collect();
        let bands = parallel::map(&starts, |&start| self.refine_band(base, start, band));
        bands.concat()
    }

    /// Refined choices for the `band` rows from `start`. Rows are refined in
    /// order, as each sees the choices before it; a row's five candidates are
    /// scored at once on idle cores.
    fn refine_band(&self, base: &[u8], start: usize, band: usize) -> Vec<u8> {
        let end = start.saturating_add(band).min(self.rows);
        let mut choices = base.to_vec();
        let mut next = start.saturating_sub(REFINE_WARM_UP);
        let mut current = None;
        let mut before = Vec::new();
        let row = Candidates {
            scorer: deflate::ContextScorer::new(),
            trials: vec![Vec::new(); 5],
            generation: 0,
        };
        parallel::lockstep(
            row,
            5,
            || (0, deflate::ContextScorer::new()),
            |row: &Candidates, (seen, scorer): &mut (u64, deflate::ContextScorer), kind| {
                // Each thread copies a row's context once, then scores from it.
                if *seen != row.generation {
                    scorer.copy_from(&row.scorer);
                    *seen = row.generation;
                }
                row.trials.get(kind).map_or(f64::MAX, |trial| scorer.bits_with(trial))
            },
            |row, scores| {
                if let (Some(r), Some(scores)) = (current, scores) {
                    let mut best = (f64::MAX, 0_u8);
                    for (kind, &bits) in (0..5_u8).zip(&scores) {
                        if bits < best.0 {
                            best = (bits, kind);
                        }
                    }
                    if let Some(choice) = choices.get_mut(r) {
                        *choice = best.1;
                    }
                }
                if next >= end {
                    return false;
                }
                let r = next;
                (next, current) = (r.saturating_add(1), Some(r));
                // The rows before are matched once; each candidate is scored
                // with the rows after it, which can match into it.
                before.clear();
                for q in r.saturating_sub(REFINE_BEFORE)..r {
                    self.push_row(&mut before, &choices, q);
                }
                let skip = before.len().saturating_sub(REFINE_BYTES);
                row.scorer.set_context(before.get(skip..).unwrap_or_default());
                let after = r.saturating_add(REFINE_AFTER).saturating_add(1).min(self.rows);
                for (kind, trial) in (0..5_u8).zip(&mut row.trials) {
                    trial.clear();
                    trial.push(kind);
                    trial.extend_from_slice(self.row(kind, r));
                    let limit = trial.len().saturating_add(REFINE_BYTES / 2);
                    for q in r.saturating_add(1)..after {
                        self.push_row(trial, &choices, q);
                    }
                    trial.truncate(limit);
                }
                row.generation = row.generation.wrapping_add(1);
                true
            },
        );
        choices.get(start..end).unwrap_or_default().to_vec()
    }

    /// Appends row `q` as filtered by its current choice, with its type byte.
    fn push_row(&self, out: &mut Vec<u8>, choices: &[u8], q: usize) {
        let kind = choices.get(q).copied().unwrap_or(0);
        out.push(kind);
        out.extend_from_slice(self.row(kind, q));
    }

    /// The filtered stream for per-row `choices`, each row prefixed with its type byte.
    pub(crate) fn assemble(&self, choices: &[u8]) -> Result<Vec<u8>> {
        let mut out =
            buffer::try_with_capacity(self.rows.saturating_mul(self.row_len.saturating_add(1)))?;
        for (r, &kind) in choices.iter().enumerate() {
            out.push(kind);
            out.extend_from_slice(self.row(kind, r));
        }
        Ok(out)
    }
}

/// Filters every row, prefixing each with its filter type byte.
pub(crate) fn apply(
    raw: &[u8],
    row_len: usize,
    distance: usize,
    strategy: Strategy,
) -> Result<Vec<u8>> {
    let rows = raw.len().checked_div(row_len).unwrap_or(0);
    let mut out = buffer::try_with_capacity(raw.len().saturating_add(rows))?;
    let zero_row = buffer::try_zeroed(row_len)?;
    let mut candidates: Vec<Vec<u8>> = match strategy {
        Strategy::Fixed(_) => vec![buffer::try_zeroed(row_len)?],
        _ => (0..5).map(|_| buffer::try_zeroed(row_len)).collect::<Result<_>>()?,
    };
    // Refining needs every row filtered every way at once; without that
    // (images too large to hold it), it chooses as `BigEnt` does.
    let strategy = if strategy == Strategy::Refine { Strategy::BigEnt } else { strategy };
    let mut scratch = match strategy {
        Strategy::Bigrams | Strategy::BigEnt | Strategy::Brute => Some(Scratch::new()?),
        _ => None,
    };
    let mut prev: &[u8] = &zero_row;
    for row in raw.chunks_exact(row_len.max(1)) {
        let (kind, index) = if let Strategy::Fixed(kind) = strategy {
            if let Some(buf) = candidates.first_mut() {
                filter_row(kind, row, prev, distance, buf);
            }
            (kind, 0)
        } else {
            for (kind, buf) in (0_u8..).zip(candidates.iter_mut()) {
                filter_row(kind, row, prev, distance, buf);
            }
            let mut best = (f64::MAX, 0);
            for (kind, candidate) in (0_u8..).zip(&candidates) {
                #[allow(clippy::cast_precision_loss, reason = "a sum used as a score")]
                let score = match (strategy, scratch.as_mut()) {
                    (Strategy::MinSum, _) => min_sum_score(candidate) as f64,
                    (Strategy::Bigrams, Some(s)) => s.distinct_pairs(candidate),
                    (Strategy::BigEnt, Some(s)) => s.pair_entropy(candidate),
                    (Strategy::Brute, Some(s)) => s.compressed_after_context(kind, candidate),
                    _ => entropy_score(candidate),
                };
                if score < best.0 {
                    best = (score, usize::from(kind));
                }
            }
            (u8::try_from(best.1).unwrap_or(0), best.1)
        };
        let chosen = candidates.get(index).map_or(row, Vec::as_slice);
        out.push(kind);
        out.extend_from_slice(chosen);
        if let (Strategy::Brute, Some(s)) = (strategy, scratch.as_mut()) {
            s.remember(kind, chosen, row_len);
        }
        prev = row;
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation, clippy::manual_midpoint)]
mod tests {
    use super::{Strategy, apply, paeth};

    /// Reverses the filters, as a decoder does.
    fn unfilter(filtered: &[u8], row_len: usize, distance: usize) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for (r, line) in filtered.chunks(row_len + 1).enumerate() {
            let (kind, data) = (line[0], &line[1..]);
            for (i, &x) in data.iter().enumerate() {
                let left = if i >= distance { out[r * row_len + i - distance] } else { 0 };
                let up = if r > 0 { out[(r - 1) * row_len + i] } else { 0 };
                let up_left =
                    if r > 0 && i >= distance { out[(r - 1) * row_len + i - distance] } else { 0 };
                let predictor = match kind {
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                    4 => paeth(left, up, up_left),
                    _ => 0,
                };
                out.push(x.wrapping_add(predictor));
            }
        }
        out
    }

    #[test]
    fn every_strategy_is_reversible() {
        let raw: Vec<u8> = (0..12 * 9).map(|i: u32| ((i * 37) ^ (i / 12 * 11)) as u8).collect();
        for distance in [1, 3, 4] {
            let strategies = [
                Strategy::Bigrams,
                Strategy::BigEnt,
                Strategy::Brute,
                Strategy::Refine,
                Strategy::MinSum,
                Strategy::Entropy,
                Strategy::Fixed(0),
                Strategy::Fixed(1),
                Strategy::Fixed(2),
                Strategy::Fixed(3),
                Strategy::Fixed(4),
            ];
            for strategy in strategies {
                let filtered = apply(&raw, 12, distance, strategy).unwrap();
                assert_eq!(filtered.len(), raw.len() + 9);
                assert_eq!(
                    unfilter(&filtered, 12, distance),
                    raw,
                    "{strategy:?} distance {distance}"
                );
            }
        }
    }

    #[test]
    fn precomputed_filters_match_direct_filtering() {
        let raw: Vec<u8> = (0..16 * 7).map(|i: u32| ((i * 53) ^ (i / 16 * 7)) as u8).collect();
        let all = super::AllFilters::new(&raw, 16, 3).unwrap();
        let strategies = [
            Strategy::Bigrams,
            Strategy::BigEnt,
            Strategy::Brute,
            Strategy::MinSum,
            Strategy::Entropy,
            Strategy::Fixed(3),
        ];
        for strategy in strategies {
            let direct = apply(&raw, 16, 3, strategy).unwrap();
            assert_eq!(
                all.assemble(&all.choose(strategy).unwrap()).unwrap(),
                direct,
                "{strategy:?}"
            );
        }
    }

    #[test]
    fn refined_choices_are_reversible() {
        let raw: Vec<u8> =
            (0..24 * 40).map(|i: u32| ((i * 29) ^ (i / 24 * 13) ^ (i / 7)) as u8).collect();
        for distance in [1, 3] {
            let all = super::AllFilters::new(&raw, 24, distance).unwrap();
            let choices = all.choose(Strategy::Refine).unwrap();
            assert_eq!(choices.len(), 40);
            let filtered = all.assemble(&choices).unwrap();
            assert_eq!(unfilter(&filtered, 24, distance), raw, "distance {distance}");
        }
    }

    #[test]
    fn paeth_matches_the_specification() {
        assert_eq!(paeth(10, 20, 10), 20);
        assert_eq!(paeth(20, 10, 10), 20);
        assert_eq!(paeth(10, 10, 20), 10);
        assert_eq!(paeth(0, 255, 255), 0);
    }
}
