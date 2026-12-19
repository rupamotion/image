//! PNG encoding: tries lossless layouts and filter strategies, keeps the
//! smallest, and checks the result decodes to exactly the input pixels.

use std::sync::Mutex;

use rupamotion_image_core::{Effort, Error, Image, Limits, Result};

use crate::chunk::{Chunk, SIGNATURE, write_chunk};
use crate::deflate::{self, Estimator, Level};
use crate::filter::{AllFilters, Strategy};
use crate::reduce::{self, Allowed, ColorType, Plan};
use crate::{decode, filter, lossy, parallel};

/// PNG encoding and optimization settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Options {
    /// How hard to search for the smallest file.
    pub effort: Effort,
    /// Keep text, time, Exif and unknown safe-to-copy chunks when optimizing.
    /// Color and resolution chunks are always kept.
    pub keep_metadata: bool,
    /// Lossy mode: reduce the image to a palette of at most 256 colors when
    /// it stays at least this good (0 to 100; 80 is a good default). `None`
    /// keeps every pixel exactly.
    pub quality: Option<u8>,
}

impl Options {
    /// Options with the given effort and metadata stripped.
    #[must_use]
    pub const fn with_effort(effort: Effort) -> Self {
        Self { effort, keep_metadata: false, quality: None }
    }
}

/// Chunks that must come before `PLTE` (and so before `IDAT`).
const BEFORE_PLTE: [&[u8; 4]; 7] = [b"iCCP", b"sRGB", b"gAMA", b"cHRM", b"cICP", b"mDCV", b"cLLI"];

/// Encodes an image as the smallest PNG this crate can find for it. Lossless
/// for 8- and 16-bit images; float samples are stored as 16-bit.
///
/// # Errors
///
/// [`Error::Unrepresentable`] for images PNG cannot hold, [`Error::OutOfMemory`],
/// or [`Error::Internal`] if the self-check finds the output does not decode
/// to the input pixels.
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    encode_with(image, *options, &[], Allowed::ANY)
}

/// Encodes with extra chunks copied in, limited to `allowed` color types.
pub(crate) fn encode_with(
    image: &Image,
    options: Options,
    extra: &[Chunk<'_>],
    allowed: Allowed,
) -> Result<Vec<u8>> {
    // Lossy mode quantizes first; the palette image is then stored exactly.
    // A color profile that restricts output to gray rules a color palette out.
    let quantized = match options.quality {
        Some(quality) if allowed.color => lossy::quantize(image, quality)?,
        _ => None,
    };
    let Some(quantized) = quantized else { return encode_exact(image, options, extra, allowed) };
    let lossy = encode_exact(&quantized, options, extra, allowed)?;
    // Dithering noise can cost more than perfectly predictable pixels (smooth
    // synthetic gradients): lossy mode never returns more than lossless does.
    // A quick lossless pass tells whether the full one is worth running.
    let quick = encode_exact(image, Options::with_effort(Effort::Fast), extra, allowed)?;
    if quick.len() >= lossy.len() {
        return Ok(lossy);
    }
    let lossless = encode_exact(image, Options { quality: None, ..options }, extra, allowed)?;
    Ok([lossy, quick, lossless].into_iter().min_by_key(Vec::len).unwrap_or_default())
}

/// Encodes `image` exactly as given.
fn encode_exact(
    image: &Image,
    options: Options,
    extra: &[Chunk<'_>],
    allowed: Allowed,
) -> Result<Vec<u8>> {
    let analysis = reduce::analyze(image)?;
    let plans = reduce::plans(&analysis, options.effort, allowed);
    // Trials are ranked by a light optimal parse, which orders filter choices
    // the way the final compression will; lazy matching often does not.
    let search = match options.effort {
        Effort::Fast => {
            Search { level: Level::Default, finalists: 1, estimator: &Estimator::QUICK }
        }
        Effort::Default => {
            Search { level: Level::Best, finalists: 1, estimator: &Estimator::QUICK }
        }
        _ => Search { level: Level::Exhaustive, finalists: 3, estimator: &Estimator::THOROUGH },
    };

    let layouts = Layouts::new(image, &analysis, plans)?;
    // Every (plan, filter strategy) pair to try.
    let trials: Vec<(usize, Strategy)> = layouts
        .plans
        .iter()
        .enumerate()
        .flat_map(|(index, plan)| {
            let simple = plan.color == ColorType::Indexed || plan.depth < 8;
            filter::strategies(simple, options.effort).into_iter().map(move |s| (index, s))
        })
        .collect();
    let ranked = if trials.len() <= search.finalists {
        (0..trials.len()).collect()
    } else {
        layouts.rank(&trials, &search)?
    };
    // Trials that filter alike are compressed once.
    let ranked = layouts.distinct(&trials, &ranked)?;
    let finals = parallel::map(&ranked, |&i| {
        let trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
        Ok((deflate::zlib(&layouts.stream(*trial, None)?, search.level)?, trial.0))
    });
    let (idat, index) = finals
        .into_iter()
        .collect::<Result<Vec<(Vec<u8>, usize)>>>()?
        .into_iter()
        .min_by_key(|(compressed, index)| compressed.len().saturating_add(layouts.overhead(*index)))
        .ok_or(Error::Internal { reason: "no PNG layout was tried" })?;
    let plan = layouts.plans.get(index).ok_or(Error::Internal { reason: "PNG plan index" })?;
    let png = assemble(plan, image.width(), image.height(), extra, &idat)?;

    // Self-check through an independent decoder: never return a wrong image.
    let decoded = decode::decode(&png, &Limits::UNLIMITED)?;
    if !decoded.same_pixels(&analysis.canonical) {
        return Err(Error::Internal { reason: "PNG output does not match the input pixels" });
    }
    Ok(png)
}

/// The candidate layouts with their scanlines, filtered five ways when that fits in memory.
struct Layouts {
    plans: Vec<Plan>,
    raws: Vec<Vec<u8>>,
    row_lens: Vec<usize>,
    /// Every row of every layout under each filter type: strategies then only
    /// choose a filter per row instead of filtering again.
    filtered: Option<Vec<AllFilters>>,
    /// Per-row choices already made, by trial: some strategies are slow.
    chosen: Mutex<Vec<(Trial, Vec<u8>)>>,
    /// Estimated sizes already made, by layout and filtered stream.
    estimated: Mutex<Vec<((usize, Key), usize)>>,
}

impl Layouts {
    fn new(image: &Image, analysis: &reduce::Analysis, plans: Vec<Plan>) -> Result<Self> {
        let raws = plans
            .iter()
            .map(|plan| reduce::scanlines(plan, analysis))
            .collect::<Result<Vec<_>>>()?;
        let row_lens =
            plans.iter().map(|plan| plan.row_len(image.width())).collect::<Result<Vec<_>>>()?;
        let total: usize = raws.iter().map(Vec::len).sum();
        let filtered = if total.saturating_mul(5) <= CACHE_BUDGET {
            let indices: Vec<usize> = (0..plans.len()).collect();
            let all = parallel::map(&indices, |&i| {
                let (plan, (raw, &row_len)) = plans
                    .get(i)
                    .zip(raws.get(i).zip(row_lens.get(i)))
                    .ok_or(Error::Internal { reason: "PNG plan index" })?;
                AllFilters::new(raw, row_len, plan.filter_distance())
            });
            Some(all.into_iter().collect::<Result<_>>()?)
        } else {
            None
        };
        Ok(Self {
            plans,
            raws,
            row_lens,
            filtered,
            chosen: Mutex::new(Vec::new()),
            estimated: Mutex::new(Vec::new()),
        })
    }

    fn overhead(&self, index: usize) -> usize {
        self.plans.get(index).map_or(0, Plan::chunk_overhead)
    }

    /// Filters a layout's scanlines from scratch with `strategy`.
    fn apply(&self, index: usize, strategy: Strategy) -> Result<Vec<u8>> {
        let (plan, (raw, &row_len)) = self
            .plans
            .get(index)
            .zip(self.raws.get(index).zip(self.row_lens.get(index)))
            .ok_or(Error::Internal { reason: "PNG plan index" })?;
        filter::apply(raw, row_len, plan.filter_distance(), strategy)
    }

    /// What identifies a trial's filtered stream: its per-row filter choices,
    /// or a hash of the stream.
    fn identify(&self, trial: (usize, Strategy)) -> Result<Key> {
        match self.filtered.as_ref().and_then(|all| all.get(trial.0)) {
            Some(all) => self.choices(all, trial).map(Key::Choices),
            None => Ok(Key::Digest(digest(&self.apply(trial.0, trial.1)?))),
        }
    }

    /// A trial's per-row filter choices, made once.
    fn choices(&self, all: &AllFilters, trial: (usize, Strategy)) -> Result<Vec<u8>> {
        let known = |chosen: &[(Trial, Vec<u8>)]| {
            chosen.iter().find(|(t, _)| *t == trial).map(|(_, c)| c.clone())
        };
        if let Some(choices) = self.chosen.lock().ok().and_then(|c| known(&c)) {
            return Ok(choices);
        }
        let choices = match trial.1 {
            // Refine starts from BigEnt's choices, which another trial makes too.
            Strategy::Refine => all.refine_from(&self.choices(all, (trial.0, Strategy::BigEnt))?),
            strategy => all.choose(strategy)?,
        };
        if let Ok(mut chosen) = self.chosen.lock() {
            chosen.push((trial, choices.clone()));
        }
        Ok(choices)
    }

    /// A trial's filtered stream, reusing its filter choices when known.
    fn stream(&self, trial: (usize, Strategy), key: Option<&Key>) -> Result<Vec<u8>> {
        match (self.filtered.as_ref().and_then(|all| all.get(trial.0)), key) {
            (Some(all), Some(Key::Choices(choices))) => all.assemble(choices),
            (Some(all), _) => all.assemble(&self.choices(all, trial)?),
            (None, _) => self.apply(trial.0, trial.1),
        }
    }

    /// Estimated sizes of the given trials, as (size, trial index), skipping
    /// trials whose filtered stream repeats one already estimated.
    fn estimate(
        &self,
        trials: &[(usize, Strategy)],
        which: &[usize],
        search: &Search,
    ) -> Result<Vec<(usize, usize)>> {
        // Strategies often choose the same filters: each distinct stream is
        // estimated once, by the first trial to find it, as soon as its
        // filters are chosen, so cheap trials are estimated while slow
        // strategies are still choosing.
        let claimed = Mutex::new(std::collections::HashSet::new());
        let found = parallel::map(which, |&i| -> Result<(Key, Option<usize>)> {
            let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
            let key = self.identify(trial)?;
            let fresh = claimed
                .lock()
                .map_err(|_| Error::Internal { reason: "PNG estimate lock" })?
                .insert((trial.0, key.clone()));
            if !fresh {
                return Ok((key, None));
            }
            // An earlier round may have estimated this stream already.
            let known = self.estimated.lock().ok().and_then(|known| {
                known
                    .iter()
                    .find(|((plan, k), _)| *plan == trial.0 && *k == key)
                    .map(|&(_, size)| size)
            });
            if let Some(size) = known {
                return Ok((key, Some(size)));
            }
            let stream = self.stream(trial, Some(&key))?;
            let size = deflate::estimate_all(&[&stream], search.estimator).first().copied();
            // Sizes include the palette chunks, so layouts compare by total file size.
            let size = size.map(|size| size.saturating_add(self.overhead(trial.0)));
            if let (Some(size), Ok(mut known)) = (size, self.estimated.lock()) {
                known.push(((trial.0, key.clone()), size));
            }
            Ok((key, size))
        });
        let found = found.into_iter().collect::<Result<Vec<_>>>()?;
        let mut sizes = std::collections::HashMap::new();
        for (&i, (key, size)) in which.iter().zip(&found) {
            if let (Some(trial), Some(size)) = (trials.get(i), size) {
                sizes.insert((trial.0, key), *size);
            }
        }
        // The first trial of each distinct stream, in the order given.
        let mut seen = std::collections::HashSet::new();
        Ok(which
            .iter()
            .zip(&found)
            .filter_map(|(&i, (key, _))| {
                let plan = trials.get(i)?.0;
                let size = *sizes.get(&(plan, key))?;
                seen.insert((plan, key)).then_some((size, i))
            })
            .collect())
    }

    /// Ranks the trials with a sampled light optimal parse, which orders
    /// filter choices the way the final compression will (lazy matching often
    /// does not), and returns the best trial of each layout, up to
    /// `search.finalists`.
    fn rank(&self, trials: &[(usize, Strategy)], search: &Search) -> Result<Vec<usize>> {
        // Layouts first: an unfiltered and a MinSum trial each, as either can
        // suit a layout best. A layout far behind the best (8-bit gray against
        // a 1-bit palette, say) is not worth all its filters.
        let typical = [Strategy::Fixed(0), Strategy::MinSum];
        let representatives: Vec<usize> = (0..trials.len())
            .filter(|&i| trials.get(i).is_some_and(|t| typical.contains(&t.1)))
            .collect();
        let mut sizes = vec![None; trials.len()];
        if self.plans.len() > 1 {
            for (size, i) in self.estimate(trials, &representatives, search)? {
                if let Some(slot) = sizes.get_mut(i) {
                    *slot = Some(size);
                }
            }
        }
        let best = sizes.iter().flatten().copied().min().unwrap_or(usize::MAX);
        let contender = |plan: usize| {
            let mut tried = representatives
                .iter()
                .filter(|&&i| trials.get(i).is_some_and(|t| t.0 == plan))
                .filter_map(|&i| sizes.get(i).copied().flatten())
                .peekable();
            tried.peek().is_none() || tried.any(|size| size <= best.saturating_add(best / 4))
        };
        let remaining: Vec<usize> = (0..trials.len())
            .filter(|&i| sizes.get(i).copied().flatten().is_none())
            .filter(|&i| trials.get(i).is_some_and(|t| contender(t.0)))
            .collect();
        let mut order: Vec<(usize, usize)> =
            sizes.iter().enumerate().filter_map(|(i, size)| size.map(|size| (size, i))).collect();
        order.extend(self.estimate(trials, &remaining, search)?);
        order.sort_unstable();
        // The best trial of each layout: a layout that loses the quick round
        // (gray against a palette, say) can still win the final compression.
        // Layouts within `TIE` of the best are too close for the estimate to
        // call, so they get the final compression as well.
        let mut seen_plans = Vec::new();
        let leaders: Vec<(usize, usize)> = order
            .iter()
            .copied()
            .filter(|&(_, i)| {
                let plan = trials.get(i).map(|trial| trial.0);
                let first = !seen_plans.contains(&plan);
                seen_plans.push(plan);
                first
            })
            .collect();
        let best = leaders.first().map_or(0, |&(size, _)| size);
        let tie = best.saturating_add(best / TIE);
        let mut chosen: Vec<usize> = leaders
            .iter()
            .enumerate()
            .filter(|&(rank, &(size, _))| rank < search.finalists || size <= tie)
            .take(search.finalists.max(MAX_TIED))
            .map(|(_, &(_, i))| i)
            .collect();
        // Trials of one layout this close are too close to call as well: they
        // get the final compression too where that is cheap, or at the
        // highest effort.
        let affordable = |i: usize| {
            search.finalists > 1
                || trials.get(i).is_some_and(|t| self.stream_len(t.0) <= CHEAP_FINAL)
        };
        for &(_, i) in order.iter().take_while(|&&(size, _)| size <= tie).take(MAX_TIED) {
            if affordable(i) && !chosen.contains(&i) {
                chosen.push(i);
            }
        }
        // Estimates from samples are less sure still: on screenshots, rows
        // repeat far apart, and filter choices 1 or 2 % apart in the samples
        // can be 10 % apart in full. A quick compression of the whole stream
        // overrules the estimate where it disagrees clearly; small differences
        // in it mean little, as lazy matching ranks filters less well.
        let sampled = |i: usize| {
            trials.get(i).is_some_and(|t| !search.estimator.covers(self.stream_len(t.0) / 4))
        };
        let sampled_tie = best.saturating_add(best / SAMPLED_TIE);
        let near: Vec<usize> = order
            .iter()
            .take_while(|&&(size, _)| size <= sampled_tie)
            .map(|&(_, i)| i)
            .filter(|&i| sampled(i))
            .take(SAMPLED_TIED)
            .collect();
        if near.len() > 1
            && let Some(&top) = chosen.first()
            && near.contains(&top)
        {
            let quick = self.quick_sizes(trials, &near)?;
            let top_quick = near.iter().zip(&quick).find(|&(&i, _)| i == top).map(|(_, &q)| q);
            let clear = top_quick.map_or(0, |q| q.saturating_sub(q / TIE));
            if let Some((&winner, _)) = near
                .iter()
                .zip(&quick)
                .filter(|&(_, &size)| size < clear)
                .min_by_key(|&(_, &size)| size)
            {
                chosen.retain(|&i| i != winner);
                chosen.insert(0, winner);
                if search.finalists == 1 {
                    // The quick round replaces the estimate's pick.
                    chosen.retain(|&i| i == winner || !near.contains(&i));
                }
            }
        }
        Ok(chosen)
    }

    /// For each of `which`, the position in `which` of the first trial whose
    /// filtered stream is the same (its own position if none is earlier).
    fn first_alike(&self, trials: &[Trial], which: &[usize]) -> Result<Vec<usize>> {
        if self.filtered.is_none() {
            // Telling streams apart would mean filtering them again.
            return Ok((0..which.len()).collect());
        }
        let keys = which
            .iter()
            .map(|&i| {
                let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
                Ok((trial.0, self.identify(trial)?))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(keys
            .iter()
            .enumerate()
            .map(|(n, key)| keys.iter().position(|k| k == key).unwrap_or(n))
            .collect())
    }

    /// Sizes of each of `which` after a quick compression of its whole
    /// stream; trials that filter alike are compressed once.
    fn quick_sizes(&self, trials: &[Trial], which: &[usize]) -> Result<Vec<usize>> {
        let fresh = self.distinct(trials, which)?;
        let sizes = parallel::map(&fresh, |&i| {
            let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
            Ok(deflate::zlib(&self.stream(trial, None)?, Level::Default)?.len())
        });
        let sizes = sizes.into_iter().collect::<Result<Vec<usize>>>()?;
        let first = self.first_alike(trials, which)?;
        Ok(first
            .iter()
            .map(|&f| {
                let i = which.get(f).copied();
                let at = fresh.iter().position(|&t| Some(t) == i);
                at.and_then(|at| sizes.get(at).copied()).unwrap_or(usize::MAX)
            })
            .collect())
    }

    /// `which` without trials whose filtered stream an earlier one has.
    fn distinct(&self, trials: &[Trial], which: &[usize]) -> Result<Vec<usize>> {
        let first = self.first_alike(trials, which)?;
        Ok(which
            .iter()
            .zip(&first)
            .enumerate()
            .filter(|&(n, (_, &f))| f == n)
            .map(|(_, (&i, _))| i)
            .collect())
    }

    /// Length of a layout's filtered stream: its scanlines plus one filter byte per row.
    fn stream_len(&self, index: usize) -> usize {
        let raw = self.raws.get(index).map_or(0, Vec::len);
        let row_len = self.row_lens.get(index).copied().unwrap_or(1);
        raw.saturating_add(raw.checked_div(row_len).unwrap_or(0))
    }
}

/// How hard to search: the final compression level, how many trials get it,
/// and how trials are ranked.
struct Search {
    level: Level,
    finalists: usize,
    estimator: &'static Estimator,
}

/// A fast 64-bit hash, to recognize identical filtered streams.
fn digest(bytes: &[u8]) -> u64 {
    let (words, tail) = bytes.as_chunks::<8>();
    let mix = |hash: u64, value: u64| (hash ^ value).wrapping_mul(0x0100_0000_01B3).rotate_left(29);
    let hash =
        words.iter().fold(0xCBF2_9CE4_8422_2325, |hash, w| mix(hash, u64::from_le_bytes(*w)));
    tail.iter().fold(hash, |hash, &b| mix(hash, u64::from(b)))
}

/// Layouts estimated within 1/`TIE` of the best layout get the final
/// compression too.
const TIE: usize = 100;
/// Most layouts compressed in full when estimates tie.
const MAX_TIED: usize = 3;
/// Filtered streams up to this size are cheap enough to compress in full
/// whenever their estimates tie.
const CHEAP_FINAL: usize = 1 << 20;
/// Sampled estimates within 1/`SAMPLED_TIE` of the best are too close to
/// call, and the first `SAMPLED_TIED` of them get a quick round.
const SAMPLED_TIE: usize = 50;
const SAMPLED_TIED: usize = 4;

/// A layout (by index) and a filter strategy.
type Trial = (usize, Strategy);

/// What identifies a trial's filtered stream.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Choices(Vec<u8>),
    Digest(u64),
}

/// Most bytes of precomputed filtered rows kept in memory.
const CACHE_BUDGET: usize = 256 << 20;

fn assemble(
    plan: &Plan,
    width: u32,
    height: u32,
    extra: &[Chunk<'_>],
    idat: &[u8],
) -> Result<Vec<u8>> {
    let extra_len: usize = extra.iter().map(|c| c.data.len().saturating_add(12)).sum();
    let mut out = rupamotion_image_core::buffer::try_with_capacity(
        idat.len().saturating_add(extra_len).saturating_add(1024),
    )?;
    out.extend_from_slice(&SIGNATURE);

    let mut ihdr = [0_u8; 13];
    for (dst, src) in
        ihdr.iter_mut().zip(width.to_be_bytes().into_iter().chain(height.to_be_bytes()))
    {
        *dst = src;
    }
    // Depth, color type; compression, filter and interlace methods stay 0.
    if let Some(fields) = ihdr.get_mut(8..10) {
        fields.copy_from_slice(&[plan.depth, plan.color as u8]);
    }
    write_chunk(&mut out, *b"IHDR", &ihdr)?;

    let (early, late): (Vec<&Chunk<'_>>, Vec<&Chunk<'_>>) =
        extra.iter().partition(|c| BEFORE_PLTE.contains(&&c.kind));
    for chunk in early {
        write_chunk(&mut out, chunk.kind, chunk.data)?;
    }
    if let Some(plte) = plan.plte() {
        write_chunk(&mut out, *b"PLTE", &plte)?;
    }
    if let Some(trns) = plan.trns() {
        write_chunk(&mut out, *b"tRNS", &trns)?;
    }
    for chunk in late {
        write_chunk(&mut out, chunk.kind, chunk.data)?;
    }
    for part in idat.chunks(0x7FFF_FFFF) {
        write_chunk(&mut out, *b"IDAT", part)?;
    }
    write_chunk(&mut out, *b"IEND", &[])?;
    Ok(out)
}
