//! PNG scanline filters (RFC 2083 §6) and strategies for choosing them.

use std::ops::Range;

use rupamotion_image_core::{Effort, Error, Result, buffer};

use crate::memory::try_filled;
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

/// Scanlines to filter, made on demand: a layout can take far more memory
/// than the image it was made from.
pub(crate) trait Rows: Sync {
    /// Bytes per row, without the filter byte.
    fn row_len(&self) -> usize;
    fn rows(&self) -> usize;
    /// Distance in bytes to the same byte of the previous pixel.
    fn distance(&self) -> usize;
    /// Passes each of `rows`, unfiltered, to `each` in order.
    fn for_rows(&self, rows: Range<usize>, each: &mut dyn FnMut(&[u8])) -> Result<()>;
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
/// Bytes per band when filters are chosen on all cores.
const BAND: usize = 1 << 20;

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
    match kind {
        1 => subtract(row, prev, distance, out, |left, _, _| left),
        2 => subtract(row, prev, distance, out, |_, up, _| up),
        3 => subtract(row, prev, distance, out, |left, up, _| left.midpoint(up)),
        4 => subtract(row, prev, distance, out, paeth),
        _ => subtract(row, prev, distance, out, |_, _, _| 0),
    }
}

/// Subtracts from each byte what `predict` makes of the bytes to the left,
/// above and above left. One loop per filter type, without lookups at the
/// row's start, so that the compiler can vectorize it.
fn subtract(
    row: &[u8],
    prev: &[u8],
    distance: usize,
    out: &mut [u8],
    predict: impl Fn(u8, u8, u8) -> u8,
) {
    let (out_first, out_rest) = out.split_at_mut(distance.min(out.len()));
    for ((dst, &x), &up) in out_first.iter_mut().zip(row).zip(prev) {
        *dst = x.wrapping_sub(predict(0, up, 0));
    }
    let current = row.iter().skip(distance).zip(prev.iter().skip(distance));
    let before = row.iter().zip(prev);
    for ((dst, (&x, &up)), (&left, &up_left)) in out_rest.iter_mut().zip(current).zip(before) {
        *dst = x.wrapping_sub(predict(left, up, up_left));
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
        Ok(Self {
            seen: try_filled(0, 1024)?,
            counts: try_filled(0, 65536)?,
            touched: Vec::new(),
            context: Vec::new(),
            trial: Vec::new(),
            scorer: deflate::ContextScorer::new(),
        })
    }

    /// The filter type `strategy` picks for the next row, given the row
    /// filtered with each type.
    fn pick(&mut self, strategy: Strategy, candidates: [&[u8]; 5]) -> u8 {
        let mut best = (f64::MAX, 0_u8, candidates[0]);
        for (kind, candidate) in (0_u8..).zip(candidates) {
            #[allow(clippy::cast_precision_loss, reason = "a sum used as a score")]
            let score = match strategy {
                Strategy::MinSum => min_sum_score(candidate) as f64,
                Strategy::Bigrams => self.distinct_pairs(candidate),
                Strategy::BigEnt => self.pair_entropy(candidate),
                Strategy::Brute => self.compressed_after_context(kind, candidate),
                _ => entropy_score(candidate),
            };
            if score < best.0 {
                best = (score, kind, candidate);
            }
        }
        if strategy == Strategy::Brute {
            self.remember(best.1, best.2);
        }
        best.1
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

    fn remember(&mut self, kind: u8, bytes: &[u8]) {
        self.context.push(kind);
        self.context.extend_from_slice(bytes);
        let keep = BRUTE_CONTEXT_ROWS.saturating_mul(bytes.len().saturating_add(1));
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
    pub(crate) fn new(source: &impl Rows) -> Result<Self> {
        let (row_len, rows) = (source.row_len(), source.rows());
        let mut raw = buffer::try_with_capacity(row_len.saturating_mul(rows))?;
        source.for_rows(0..rows, &mut |row| raw.extend_from_slice(row))?;
        let zero_row = buffer::try_zeroed(row_len)?;
        // One filter type per core: rows only depend on the raw row above.
        let filtered = parallel::map(&[1_u8, 2, 3, 4], |&kind| {
            let mut filtered = buffer::try_zeroed(raw.len())?;
            let mut prev: &[u8] = &zero_row;
            let rows_in = raw.chunks_exact(row_len.max(1));
            for (row, dst) in rows_in.zip(filtered.chunks_exact_mut(row_len.max(1))) {
                filter_row(kind, row, prev, source.distance(), dst);
                prev = row;
            }
            Ok(filtered)
        });
        let filtered = filtered.into_iter().collect::<Result<Vec<_>>>()?;
        // Type 0 leaves the rows as they are.
        let by_type = std::iter::once(raw).chain(filtered).collect();
        Ok(Self { row_len, rows, by_type })
    }

    fn row(&self, kind: usize, r: usize) -> &[u8] {
        let at = r.saturating_mul(self.row_len);
        self.by_type
            .get(kind)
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
        let pick = |r| scratch.pick(strategy, std::array::from_fn(|kind| self.row(kind, r)));
        Ok((0..self.rows).map(pick).collect())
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
                    trial.extend_from_slice(self.row(usize::from(kind), r));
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
        out.extend_from_slice(self.row(usize::from(kind), q));
    }

    /// Bytes `range` of the filtered stream for per-row `choices`, each row
    /// prefixed with its type byte.
    pub(crate) fn stream(&self, choices: &[u8], range: Range<usize>) -> Result<Vec<u8>> {
        let (rows, mut out) = lines(range.clone(), self.row_len, self.rows)?;
        let first = rows.start;
        for r in rows {
            self.push_row(&mut out, choices, r);
        }
        Ok(cut(out, &range, first, self.row_len))
    }
}

/// The rows that hold bytes `range` of a filtered stream, and an empty buffer
/// for them with their type bytes.
fn lines(range: Range<usize>, row_len: usize, rows: usize) -> Result<(Range<usize>, Vec<u8>)> {
    let line = row_len.saturating_add(1);
    let first = range.start.checked_div(line).unwrap_or(0).min(rows);
    let last = range.end.div_ceil(line).min(rows);
    let len = last.saturating_sub(first).saturating_mul(line);
    Ok((first..last, buffer::try_with_capacity(len)?))
}

/// Cuts whole lines, from row `first` on, down to bytes `range` of the stream.
fn cut(mut lines: Vec<u8>, range: &Range<usize>, first: usize, row_len: usize) -> Vec<u8> {
    let skip = range.start.saturating_sub(first.saturating_mul(row_len.saturating_add(1)));
    lines.drain(..skip.min(lines.len()));
    lines.truncate(range.len());
    lines
}

/// The filter type `strategy` picks for each row, filtering rows as it goes:
/// for images too large for [`AllFilters`]. `Refine` needs every row filtered
/// every way at once; here it chooses as `BigEnt` does.
pub(crate) fn choose(source: &impl Rows, strategy: Strategy) -> Result<Vec<u8>> {
    let strategy = match strategy {
        Strategy::Fixed(kind) => return try_filled(kind, source.rows()),
        Strategy::Refine => Strategy::BigEnt,
        strategy => strategy,
    };
    let (row_len, rows) = (source.row_len(), source.rows());
    let band = match strategy {
        // Each choice depends on the ones before.
        Strategy::Brute => rows,
        _ => BAND.checked_div(row_len).unwrap_or(rows),
    }
    .max(1);
    let starts: Vec<usize> = (0..rows).step_by(band).collect();
    let bands = parallel::map(&starts, |&start| {
        let end = start.saturating_add(band).min(rows);
        let mut scratch = Scratch::new()?;
        let mut choices = buffer::try_with_capacity(end.saturating_sub(start))?;
        let mut filtered = buffer::try_zeroed(row_len.checked_mul(5).ok_or(Error::OutOfMemory)?)?;
        with_previous(source, start..end, |row, prev| {
            let mut candidates = [&[][..]; 5];
            let buffers = filtered.chunks_exact_mut(row_len.max(1));
            for ((kind, buffer), slot) in (0_u8..).zip(buffers).zip(&mut candidates) {
                filter_row(kind, row, prev, source.distance(), buffer);
                *slot = buffer;
            }
            choices.push(scratch.pick(strategy, candidates));
        })?;
        Ok(choices)
    });
    Ok(bands.into_iter().collect::<Result<Vec<_>>>()?.concat())
}

/// Bytes `range` of the filtered stream for per-row `choices`, each row
/// prefixed with its type byte, filtering only the rows it takes.
pub(crate) fn stream(source: &impl Rows, choices: &[u8], range: Range<usize>) -> Result<Vec<u8>> {
    let row_len = source.row_len();
    let (rows, mut out) = lines(range.clone(), row_len, source.rows())?;
    let first = rows.start;
    let mut filtered = buffer::try_zeroed(row_len)?;
    let mut kinds = choices.iter().skip(first);
    with_previous(source, rows, |row, prev| {
        let kind = kinds.next().copied().unwrap_or(0);
        filter_row(kind, row, prev, source.distance(), &mut filtered);
        out.push(kind);
        out.extend_from_slice(&filtered);
    })?;
    Ok(cut(out, &range, first, row_len))
}

/// Passes each of `rows` to `each` with the row before it (zeros before the first).
fn with_previous(
    source: &impl Rows,
    rows: Range<usize>,
    mut each: impl FnMut(&[u8], &[u8]),
) -> Result<()> {
    let mut prev = buffer::try_zeroed(source.row_len())?;
    // The row before the first is read for its bytes only.
    let mut warm_up = rows.start > 0;
    source.for_rows(rows.start.saturating_sub(1)..rows.end, &mut |row| {
        if !std::mem::take(&mut warm_up) {
            each(row, &prev);
        }
        prev.copy_from_slice(row);
    })
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation, clippy::manual_midpoint)]
mod tests {
    use super::{AllFilters, Rows, Strategy, choose, paeth, stream};
    use rupamotion_image_core::Result;

    /// Scanlines held in memory: bytes, row length, filter distance.
    struct Raw<'a>(&'a [u8], usize, usize);

    impl Rows for Raw<'_> {
        fn row_len(&self) -> usize {
            self.1
        }
        fn rows(&self) -> usize {
            self.0.len() / self.1
        }
        fn distance(&self) -> usize {
            self.2
        }
        fn for_rows(
            &self,
            rows: std::ops::Range<usize>,
            each: &mut dyn FnMut(&[u8]),
        ) -> Result<()> {
            self.0.chunks(self.1).take(rows.end).skip(rows.start).for_each(each);
            Ok(())
        }
    }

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
                let source = Raw(&raw, 12, distance);
                let choices = choose(&source, strategy).unwrap();
                let filtered = stream(&source, &choices, 0..13 * 9).unwrap();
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
        let source = Raw(&raw, 16, 3);
        let all = AllFilters::new(&source).unwrap();
        let strategies = [
            Strategy::Bigrams,
            Strategy::BigEnt,
            Strategy::Brute,
            Strategy::MinSum,
            Strategy::Entropy,
            Strategy::Fixed(3),
        ];
        for strategy in strategies {
            let choices = choose(&source, strategy).unwrap();
            assert_eq!(all.choose(strategy).unwrap(), choices, "{strategy:?}");
            let whole = stream(&source, &choices, 0..17 * 7).unwrap();
            // Any part of the stream, on row borders or not.
            for range in [0..17 * 7, 0..1, 16..18, 17..51, 40..100, 118..119] {
                let part = &whole[range.clone()];
                assert_eq!(stream(&source, &choices, range.clone()).unwrap(), part);
                assert_eq!(all.stream(&choices, range).unwrap(), part);
            }
        }
    }

    #[test]
    fn choices_do_not_depend_on_bands() {
        // Rows of 64 KiB: more than one band.
        let raw: Vec<u8> =
            (0..(40 << 16)).map(|i: u32| (i.wrapping_mul(2_654_435_761) >> 25) as u8).collect();
        let source = Raw(&raw, 1 << 16, 4);
        let all = AllFilters::new(&source).unwrap();
        for strategy in [Strategy::MinSum, Strategy::BigEnt] {
            assert_eq!(choose(&source, strategy).unwrap(), all.choose(strategy).unwrap());
        }
    }

    #[test]
    fn refined_choices_are_reversible() {
        let raw: Vec<u8> =
            (0..24 * 40).map(|i: u32| ((i * 29) ^ (i / 24 * 13) ^ (i / 7)) as u8).collect();
        for distance in [1, 3] {
            let all = AllFilters::new(&Raw(&raw, 24, distance)).unwrap();
            let choices = all.choose(Strategy::Refine).unwrap();
            assert_eq!(choices.len(), 40);
            let filtered = all.stream(&choices, 0..25 * 40).unwrap();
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
