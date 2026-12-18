//! Runs independent work items on all CPU cores, without dependencies.
//!
//! Where threads are unavailable (WebAssembly without threads), the work runs
//! on the calling thread instead, so callers never need to know.

use std::num::NonZero;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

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
        let mut slots = results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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
    let slots = results.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner);
    slots.into_iter().zip(items).map(|(slot, item)| slot.unwrap_or_else(|| work(item))).collect()
}

#[cfg(test)]
mod tests {
    use super::map;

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
