//! Runs independent work items on all CPU cores, without dependencies.
//!
//! Where threads are unavailable (WebAssembly without threads), the work runs
//! on the calling thread instead, so callers never need to know.

use std::num::NonZero;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError, RwLock};

/// Extra threads running now, across all calls: nested calls get threads only
/// while cores are idle, so the cores are never oversubscribed.
static BUSY: AtomicUsize = AtomicUsize::new(0);

fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, NonZero::get))
}

/// Reserves up to `wanted` extra threads from the idle cores.
fn reserve(wanted: usize) -> usize {
    let limit = cores().saturating_sub(1);
    let mut busy = BUSY.load(Ordering::Relaxed);
    loop {
        let granted = wanted.min(limit.saturating_sub(busy));
        if granted == 0 {
            return 0;
        }
        match BUSY.compare_exchange_weak(
            busy,
            busy.saturating_add(granted),
            Ordering::AcqRel,
            Ordering::Relaxed,
        ) {
            Ok(_) => return granted,
            Err(now) => busy = now,
        }
    }
}

/// Applies `work` to every item, in parallel where possible. Results keep the
/// order of `items`.
pub(crate) fn map<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() <= 1 || cores() <= 1 {
        return items.iter().map(&work).collect();
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    // Takes the next item; false once none is left.
    let step = || {
        let index = next.fetch_add(1, Ordering::Relaxed);
        let Some(item) = items.get(index) else { return false };
        let result = work(item);
        let mut slots = results.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = slots.get_mut(index) {
            *slot = Some(result);
        }
        true
    };
    std::thread::scope(|scope| {
        // A helper hands its core back as soon as no work is left.
        let helper = || {
            while step() {}
            BUSY.fetch_sub(1, Ordering::AcqRel);
        };
        loop {
            // Cores freed by other work are taken up while items remain, so a
            // nested call that started with few threads still gets them.
            let left = items.len().saturating_sub(next.load(Ordering::Relaxed));
            if left > 1 {
                let wanted = left.saturating_sub(1).min(cores());
                for _ in 0..reserve(wanted) {
                    if std::thread::Builder::new().spawn_scoped(scope, helper).is_err() {
                        BUSY.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            // The calling thread works too instead of waiting idle.
            if !step() {
                break;
            }
        }
    });
    let slots = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    slots.into_iter().zip(items).map(|(slot, item)| slot.unwrap_or_else(|| work(item))).collect()
}

/// Where a round of [`lockstep`] stands.
struct Round<R> {
    /// Items handed out so far.
    claimed: usize,
    /// Results in, by item.
    results: Vec<Option<R>>,
    done: usize,
    stop: bool,
}

/// Runs rounds of `width` independent items, one round after another, with
/// helper threads that live for all rounds: much cheaper than [`map`] when
/// rounds are short and many. Before each round `prepare` updates the shared
/// state on the calling thread, given the last round's results (`None` before
/// the first), and returns false to stop. `work` runs each item with the
/// state and the running thread's own scratch, made by `scratch`. Helpers
/// join while cores are idle, so the results never depend on how many do.
pub(crate) fn lockstep<S, L, R>(
    state: S,
    width: usize,
    scratch: impl Fn() -> L + Sync,
    work: impl Fn(&S, &mut L, usize) -> R + Sync,
    mut prepare: impl FnMut(&mut S, Option<Vec<R>>) -> bool,
) -> S
where
    S: Send + Sync,
    R: Send,
{
    let shared = RwLock::new(state);
    let round = Mutex::new(Round { claimed: width, results: Vec::new(), done: 0, stop: false });
    let changed = Condvar::new();
    let lock = || round.lock().unwrap_or_else(PoisonError::into_inner);
    // Runs one item and hands in its result.
    let run = |item: usize, local: &mut L| {
        let result = {
            let state = shared.read().unwrap_or_else(PoisonError::into_inner);
            work(&state, local, item)
        };
        let mut now = lock();
        if let Some(slot) = now.results.get_mut(item) {
            *slot = Some(result);
        }
        now.done = now.done.saturating_add(1);
        if now.done >= width {
            changed.notify_all();
        }
    };
    // Takes the next item of the round, if any is left.
    let claim = |now: &mut Round<R>| {
        (now.claimed < width).then(|| {
            now.claimed = now.claimed.saturating_add(1);
            now.claimed.saturating_sub(1)
        })
    };
    std::thread::scope(|scope| {
        let helper = || {
            let mut local = scratch();
            let mut now = lock();
            loop {
                if now.stop {
                    break;
                }
                match claim(&mut now) {
                    Some(item) => {
                        drop(now);
                        run(item, &mut local);
                        now = lock();
                    }
                    None => now = changed.wait(now).unwrap_or_else(PoisonError::into_inner),
                }
            }
            drop(now);
            BUSY.fetch_sub(1, Ordering::AcqRel);
        };
        let mut helpers = 0;
        let mut local = scratch();
        let mut last = None;
        loop {
            let more = {
                let mut state = shared.write().unwrap_or_else(PoisonError::into_inner);
                prepare(&mut state, last.take())
            };
            if !more {
                break;
            }
            {
                let mut now = lock();
                now.claimed = 0;
                now.done = 0;
                now.results = (0..width).map(|_| None).collect();
            }
            changed.notify_all();
            // Cores freed by other work are taken up as rounds go on.
            if cores() > 1 && helpers < width.saturating_sub(1) {
                for _ in 0..reserve(width.saturating_sub(1).saturating_sub(helpers)) {
                    if std::thread::Builder::new().spawn_scoped(scope, helper).is_ok() {
                        helpers = helpers.saturating_add(1);
                    } else {
                        BUSY.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            // The calling thread works too, then waits for the rest.
            let mut now = lock();
            while let Some(item) = claim(&mut now) {
                drop(now);
                run(item, &mut local);
                now = lock();
            }
            while now.done < width {
                now = changed.wait(now).unwrap_or_else(PoisonError::into_inner);
            }
            last = Some(now.results.drain(..).collect::<Option<Vec<R>>>().unwrap_or_default());
        }
        lock().stop = true;
        changed.notify_all();
    });
    shared.into_inner().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::{lockstep, map};

    #[test]
    fn lockstep_rounds_see_the_last_results() {
        // Each round squares the items of the last round's sum.
        let rounds = std::cell::Cell::new(0);
        let total = lockstep(
            1_u64,
            5,
            || 0_u64,
            |&base, calls: &mut u64, item| {
                *calls += 1;
                base + item as u64
            },
            |base, results| {
                if let Some(results) = results {
                    assert_eq!(results, (0..5).map(|i| *base + i).collect::<Vec<_>>());
                    *base = results.iter().sum::<u64>() % 1000;
                }
                rounds.set(rounds.get() + 1);
                rounds.get() <= 200
            },
        );
        let mut expected = 1_u64;
        for _ in 0..200 {
            expected = (0..5).map(|i| expected + i).sum::<u64>() % 1000;
        }
        assert_eq!(total, expected);
    }

    #[test]
    fn nested_calls_finish() {
        let outer: Vec<u64> = (0..64).collect();
        let sums = map(&outer, |&x| map(&outer, |&y| x * y).iter().sum::<u64>());
        assert_eq!(sums, outer.iter().map(|x| x * (63 * 64 / 2)).collect::<Vec<_>>());
    }

    #[test]
    fn keeps_order_and_covers_every_item() {
        let items: Vec<u64> = (0..1000).collect();
        let squares = map(&items, |&x| x * x);
        assert_eq!(squares, items.iter().map(|x| x * x).collect::<Vec<_>>());
        assert_eq!(map(&[] as &[u8], |&x| x), Vec::<u8>::new());
    }
}
