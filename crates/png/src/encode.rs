//! PNG encoding: tries lossless layouts and filter strategies, keeps the
//! smallest, and checks the result decodes to exactly the input pixels.

use std::ops::Range;
use std::sync::Mutex;

use rupamotion_image_core::{Effort, Error, Image, Result, icc};

use crate::chunk::{Chunk, SIGNATURE, write_chunk};
use crate::deflate::{self, Estimator, Level};
use crate::filter::{AllFilters, Rows, Strategy};
use crate::reduce::{self, Allowed, ColorType, Packer, Plan};
use crate::{decode, filter, lossy, parallel};

/// PNG encoding and optimization settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Options {
    /// How hard to search for the smallest file.
    pub effort: Effort,
    /// Keep text, time, Exif and unknown safe-to-copy chunks when optimizing.
    /// Color and resolution chunks and the Exif orientation are always kept.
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
/// The image's color profile is embedded, which limits the PNG to the color
/// types the profile describes. A profile that cannot fit the pixels (gray
/// for a color image, or CMYK) is left out.
///
/// # Errors
///
/// [`Error::Unrepresentable`] for images PNG cannot hold, [`Error::OutOfMemory`],
/// or [`Error::Internal`] if the self-check finds the output does not decode
/// to the input pixels.
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    let Some((profile, allowed)) = usable_profile(image) else {
        return encode_with(image, options, &[], Allowed::ANY);
    };
    // A name of one letter, its end, and the compression method.
    let mut iccp = b"i\0\0".to_vec();
    iccp.append(&mut deflate::zlib(profile, Level::Best)?);
    let iccp = Chunk { kind: *b"iCCP", data: &iccp, after_idat: false };
    encode_with(image, options, &[iccp], allowed)
}

/// The image's color profile, if a PNG can hold it, with the color types it
/// allows.
fn usable_profile(image: &Image) -> Option<(&[u8], Allowed)> {
    let profile = image.color_profile().filter(|profile| profile.len() <= icc::MAX_LEN)?;
    match icc::space(profile)? {
        icc::ProfileSpace::Gray if image.is_grayscale() => Some((profile, Allowed::GRAY)),
        icc::ProfileSpace::Rgb => Some((profile, Allowed::COLOR)),
        _ => None,
    }
}

/// Encodes with extra chunks copied in, limited to `allowed` color types.
pub(crate) fn encode_with(
    image: &Image,
    options: &Options,
    extra: &[Chunk<'_>],
    allowed: Allowed,
) -> Result<Vec<u8>> {
    // Lossy mode quantizes first; the palette image is then stored exactly.
    // A color profile that restricts output to gray rules a color palette out.
    let quantized = match options.quality {
        Some(quality) if allowed.color => lossy::quantize(image, quality)?,
        _ => None,
    };
    let Some(quantized) = quantized else {
        return encode_exact(image, options.effort, extra, allowed);
    };
    let lossy = encode_exact(&quantized, options.effort, extra, allowed)?;
    drop(quantized);
    // Dithering noise can cost more than perfectly predictable pixels (smooth
    // synthetic gradients), so lossless may still win. The full lossless
    // search is slow: a quick pass tells whether it has a realistic chance.
    let quick = encode_exact(image, Effort::Fast, extra, allowed)?;
    let pixels = u64::from(image.width()).saturating_mul(u64::from(image.height()));
    let simple = u64::try_from(quick.len()).is_ok_and(|len| len < pixels / SIMPLE);
    let close = quick.len() / FULL_GAIN < lossy.len();
    let mut candidates = vec![lossy, quick];
    if (simple || close) && options.effort != Effort::Fast {
        candidates.push(encode_exact(image, options.effort, extra, allowed)?);
    }
    Ok(candidates.into_iter().min_by_key(Vec::len).unwrap_or_default())
}

/// The full lossless search is not expected to make a file this many times
/// smaller than the quick one: screenshots come to almost two times,
/// photographs to 1.1.
const FULL_GAIN: usize = 3;
/// Except for synthetic patterns, where it can gain ten times. They have more
/// than this many pixels per byte even after the quick one.
const SIMPLE: u64 = 64;

/// Encodes `image` exactly as given.
fn encode_exact(
    image: &Image,
    effort: Effort,
    extra: &[Chunk<'_>],
    allowed: Allowed,
) -> Result<Vec<u8>> {
    let analysis = reduce::analyze(image)?;
    let plans = reduce::plans(&analysis, effort, allowed)?;
    // Trials are ranked by a light optimal parse, which orders filter choices
    // the way the final compression will; lazy matching often does not.
    let search = match effort {
        Effort::Fast => {
            Search { level: Level::Default, finalists: 1, estimator: &Estimator::QUICK }
        }
        Effort::Default => {
            Search { level: Level::Best, finalists: 1, estimator: &Estimator::QUICK }
        }
        _ => Search { level: Level::Exhaustive, finalists: 3, estimator: &Estimator::THOROUGH },
    };

    let layouts = Layouts::new(&analysis, plans)?;
    // Every (plan, filter strategy) pair to try.
    let trials: Vec<Trial> = layouts
        .packers
        .iter()
        .enumerate()
        .flat_map(|(index, packer)| {
            let simple = packer.plan.color == ColorType::Indexed || packer.plan.depth < 8;
            filter::strategies(simple, effort).into_iter().map(move |s| (index, s))
        })
        // Without precomputed filters, `Refine` chooses as `BigEnt` does.
        .filter(|trial| trial.1 != Strategy::Refine || layouts.filtered.is_some())
        .collect();
    let ranked = if trials.len() <= search.finalists {
        (0..trials.len()).collect()
    } else {
        layouts.rank(&trials, &search)?
    };
    // Trials that filter alike are compressed once.
    let ranked = layouts.distinct(&trials, &ranked)?;
    let finals = layouts.compress(&trials, &ranked, search.level, |idat| idat)?;
    let (idat, index) = finals
        .into_iter()
        .zip(ranked.iter().filter_map(|&i| trials.get(i)))
        .map(|(idat, trial)| (idat, trial.0))
        .min_by_key(|(compressed, index)| compressed.len().saturating_add(layouts.overhead(*index)))
        .ok_or(Error::Internal { reason: "no PNG layout was tried" })?;
    let png = assemble(&layouts.packer(index)?.plan, image, extra, &idat)?;

    // Self-check through an independent decoder: never return a wrong image.
    if !decode::matches(&png, &analysis.source)? {
        return Err(Error::Internal { reason: "PNG output does not match the input pixels" });
    }
    Ok(png)
}

/// The candidate layouts, filtered five ways when that fits in memory.
struct Layouts<'a> {
    packers: Vec<Packer<'a>>,
    /// Every row of every layout under each filter type: strategies then only
    /// choose a filter per row instead of filtering again.
    filtered: Option<Vec<AllFilters>>,
    /// Per-row choices already made, by trial: some strategies are slow.
    chosen: Mutex<Vec<(Trial, Vec<u8>)>>,
    /// Estimated sizes already made, by layout and per-row choices.
    estimated: Mutex<Vec<(Stream, usize)>>,
}

impl<'a> Layouts<'a> {
    fn new(analysis: &'a reduce::Analysis<'a>, plans: Vec<Plan>) -> Result<Self> {
        let packers = plans
            .into_iter()
            .map(|plan| Packer::new(plan, &analysis.source))
            .collect::<Result<Vec<_>>>()?;
        let total = packers
            .iter()
            .fold(0_usize, |sum, p| sum.saturating_add(p.row_len().saturating_mul(p.rows())));
        let filtered = if total.saturating_mul(5) <= CACHE_BUDGET {
            let all = parallel::map(&packers, AllFilters::new);
            Some(all.into_iter().collect::<Result<_>>()?)
        } else {
            None
        };
        Ok(Self {
            packers,
            filtered,
            chosen: Mutex::new(Vec::new()),
            estimated: Mutex::new(Vec::new()),
        })
    }

    fn packer(&self, index: usize) -> Result<&Packer<'a>> {
        self.packers.get(index).ok_or(Error::Internal { reason: "PNG plan index" })
    }

    /// The precomputed rows of a layout, if there are any.
    fn all_filters(&self, index: usize) -> Option<&AllFilters> {
        self.filtered.as_ref().and_then(|all| all.get(index))
    }

    fn overhead(&self, index: usize) -> usize {
        self.packers.get(index).map_or(0, |packer| packer.plan.chunk_overhead())
    }

    /// A trial's per-row filter choices, made once. Within a layout they
    /// identify the filtered stream.
    fn choices(&self, trial: Trial) -> Result<Vec<u8>> {
        let known = |chosen: &[(Trial, Vec<u8>)]| {
            chosen.iter().find(|(t, _)| *t == trial).map(|(_, c)| c.clone())
        };
        if let Some(choices) = self.chosen.lock().ok().and_then(|c| known(&c)) {
            return Ok(choices);
        }
        let choices = match (self.all_filters(trial.0), trial.1) {
            // Refine starts from BigEnt's choices, which another trial makes too.
            (Some(all), Strategy::Refine) => {
                all.refine_from(&self.choices((trial.0, Strategy::BigEnt))?)
            }
            (Some(all), strategy) => all.choose(strategy)?,
            (None, strategy) => filter::choose(self.packer(trial.0)?, strategy)?,
        };
        if let Ok(mut chosen) = self.chosen.lock() {
            chosen.push((trial, choices.clone()));
        }
        Ok(choices)
    }

    /// Bytes `range` of a layout's stream filtered by `choices`.
    fn stream(&self, index: usize, choices: &[u8], range: Range<usize>) -> Result<Vec<u8>> {
        match self.all_filters(index) {
            Some(all) => all.stream(choices, range),
            None => filter::stream(self.packer(index)?, choices, range),
        }
    }

    /// Compresses the whole streams of `which` trials and passes each to
    /// `done`: as many at once as fit in memory.
    fn compress<R: Send>(
        &self,
        trials: &[Trial],
        which: &[usize],
        level: Level,
        done: impl Fn(Vec<u8>) -> R + Sync,
    ) -> Result<Vec<R>> {
        let one = |&i: &usize| {
            let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
            let choices = self.choices(trial)?;
            let stream = self.stream(trial.0, &choices, 0..self.stream_len(trial.0))?;
            deflate::zlib(&stream, level).map(&done)
        };
        let lens = which.iter().filter_map(|&i| trials.get(i)).map(|t| self.stream_len(t.0));
        let largest = lens.max().unwrap_or(0);
        let at_once = CACHE_BUDGET.checked_div(largest).unwrap_or(which.len()).max(1);
        which.chunks(at_once).flat_map(|group| parallel::map(group, one)).collect()
    }

    /// Estimated sizes of the given trials, as (size, trial index), skipping
    /// trials whose filtered stream repeats one already estimated.
    fn estimate(
        &self,
        trials: &[Trial],
        which: &[usize],
        search: &Search,
    ) -> Result<Vec<(usize, usize)>> {
        // Strategies often choose the same filters: each distinct stream is
        // estimated once, by the first trial to find it, as soon as its
        // filters are chosen, so cheap trials are estimated while slow
        // strategies are still choosing.
        let claimed = Mutex::new(std::collections::HashSet::new());
        let found = parallel::map(which, |&i| -> Result<(Vec<u8>, Option<usize>)> {
            let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
            let key = self.choices(trial)?;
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
            let size = deflate::estimate(self.stream_len(trial.0), search.estimator, |range| {
                self.stream(trial.0, &key, range)
            })?;
            // Sizes include the palette chunks, so layouts compare by total file size.
            let size = size.saturating_add(self.overhead(trial.0));
            if let Ok(mut known) = self.estimated.lock() {
                known.push(((trial.0, key.clone()), size));
            }
            Ok((key, Some(size)))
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
    fn rank(&self, trials: &[Trial], search: &Search) -> Result<Vec<usize>> {
        // Layouts first: an unfiltered and a MinSum trial each, as either can
        // suit a layout best. A layout far behind the best (8-bit gray against
        // a 1-bit palette, say) is not worth all its filters.
        let typical = [Strategy::Fixed(0), Strategy::MinSum];
        let representatives: Vec<usize> = (0..trials.len())
            .filter(|&i| trials.get(i).is_some_and(|t| typical.contains(&t.1)))
            .collect();
        let mut sizes = vec![None; trials.len()];
        if self.packers.len() > 1 {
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
            .filter(|&(rank, &(size, _))| {
                (rank < search.finalists && size / HOPELESS <= best) || size <= tie
            })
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
        let keys = which
            .iter()
            .map(|&i| {
                let &trial = trials.get(i).ok_or(Error::Internal { reason: "PNG trial index" })?;
                Ok((trial.0, self.choices(trial)?))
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
        let sizes = self.compress(trials, &fresh, Level::Default, |stream| stream.len())?;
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
        self.packers
            .get(index)
            .map_or(0, |p| p.row_len().saturating_add(1).saturating_mul(p.rows()))
    }
}

/// How hard to search: the final compression level, how many trials get it,
/// and how trials are ranked.
struct Search {
    level: Level,
    finalists: usize,
    estimator: &'static Estimator,
}

/// Layouts estimated within 1/`TIE` of the best layout get the final
/// compression too.
const TIE: usize = 100;
/// Layouts estimated more than this many times larger than the best are never
/// compressed in full, which would take most of the time (RGB rows of a
/// black and white image, say).
const HOPELESS: usize = 4;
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

/// A filtered stream: its layout (by index) and per-row filter choices.
type Stream = (usize, Vec<u8>);

/// Most bytes of precomputed filtered rows, or of whole streams, kept in
/// memory at once.
const CACHE_BUDGET: usize = 256 << 20;

fn assemble(plan: &Plan, image: &Image, extra: &[Chunk<'_>], idat: &[u8]) -> Result<Vec<u8>> {
    let extra_len: usize = extra.iter().map(|c| c.data.len().saturating_add(12)).sum();
    let mut out = rupamotion_image_core::buffer::try_with_capacity(
        idat.len().saturating_add(extra_len).saturating_add(1024),
    )?;
    out.extend_from_slice(&SIGNATURE);

    let mut ihdr = [0_u8; 13];
    let size = [image.width(), image.height()].map(u32::to_be_bytes);
    for (dst, src) in ihdr.iter_mut().zip(size.into_iter().flatten()) {
        *dst = src;
    }
    // Depth, color type; compression, filter and interlace methods stay 0.
    if let Some(fields) = ihdr.get_mut(8..10) {
        fields.copy_from_slice(&[plan.depth, plan.color as u8]);
    }
    write_chunk(&mut out, *b"IHDR", &ihdr)?;

    let early = |c: &&Chunk<'_>| !c.after_idat && BEFORE_PLTE.contains(&&c.kind);
    for chunk in extra.iter().filter(early) {
        write_chunk(&mut out, chunk.kind, chunk.data)?;
    }
    if let Some(plte) = plan.plte() {
        write_chunk(&mut out, *b"PLTE", &plte)?;
    }
    if let Some(trns) = plan.trns() {
        write_chunk(&mut out, *b"tRNS", &trns)?;
    }
    for chunk in extra.iter().filter(|c| !early(c) && !c.after_idat) {
        write_chunk(&mut out, chunk.kind, chunk.data)?;
    }
    for part in idat.chunks(0x7FFF_FFFF) {
        write_chunk(&mut out, *b"IDAT", part)?;
    }
    // Chunks from after the image data stay there: some mean something else before it.
    for chunk in extra.iter().filter(|c| c.after_idat) {
        write_chunk(&mut out, chunk.kind, chunk.data)?;
    }
    write_chunk(&mut out, *b"IEND", &[])?;
    Ok(out)
}
