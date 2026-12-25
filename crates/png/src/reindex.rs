//! Palette orders that put colors which touch in the image at nearby indexes,
//! so that filtered indexes become small and repetitive. Dithered and
//! photographic palettes filter and compress far better this way than
//! sorted by count or brightness.
//!
//! The order is built from how often each pair of colors touches (left-right
//! and up-down) to keep the "linear arrangement" cost low: the sum over pairs
//! of how often they touch times how far apart their indexes are.

/// How often each pair of palette entries touches.
pub(crate) struct Touches {
    n: usize,
    weights: Vec<u64>,
}

#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "indexes are below the palette length, at most 256; counts are u64"
)]
impl Touches {
    /// No pairs yet, among `n` colors.
    pub(crate) fn new(n: usize) -> Self {
        Self { n, weights: vec![0; n * n] }
    }

    /// Counts the touching pairs a row of color indexes adds: within the row,
    /// and with the row `above` (empty for the first).
    pub(crate) fn add_row(&mut self, above: &[u8], row: &[u8]) {
        let within = row.iter().zip(row.iter().skip(1));
        for (&a, &b) in within.chain(above.iter().zip(row)) {
            let (a, b) = (usize::from(a), usize::from(b));
            if a != b && a < self.n && b < self.n {
                self.weights[a * self.n + b] += 1;
                self.weights[b * self.n + a] += 1;
            }
        }
    }

    /// The same counts for the colors listed in another order: entry `i` of
    /// the result is entry `order[i]` here.
    pub(crate) fn reordered(&self, order: &[usize]) -> Self {
        let n = order.len();
        let mut weights = vec![0_u64; n * n];
        for (i, &a) in order.iter().enumerate() {
            for (j, &b) in order.iter().enumerate() {
                if a < self.n && b < self.n {
                    weights[i * n + j] = self.weight(a, b);
                }
            }
        }
        Self { n, weights }
    }

    fn weight(&self, a: usize, b: usize) -> u64 {
        self.weights[a * self.n + b]
    }

    fn row(&self, a: usize) -> &[u64] {
        &self.weights[a * self.n..(a + 1) * self.n]
    }

    /// The pair that touches most, lowest indexes first on ties.
    fn heaviest_pair(&self) -> (usize, usize) {
        let (mut best, mut most) = ((0, usize::from(self.n > 1)), 0);
        for a in 0..self.n {
            for b in a + 1..self.n {
                if self.weight(a, b) > most {
                    (best, most) = ((a, b), self.weight(a, b));
                }
            }
        }
        best
    }

    /// Zeng's greedy order: starting from the heaviest pair, repeatedly take
    /// the color most tied to those placed and insert it where it adds the
    /// least cost. Inserting anywhere, not only at either end, follows the
    /// enhanced variant of Pinho et al.
    pub(crate) fn zeng(&self) -> Vec<usize> {
        let n = self.n;
        if n < 3 {
            return (0..n).collect();
        }
        let (first, second) = self.heaviest_pair();
        let mut order = vec![first, second];
        let mut placed = vec![false; n];
        let mut ties = vec![0_u64; n];
        for &p in &order {
            placed[p] = true;
            for (tie, &w) in ties.iter_mut().zip(self.row(p)) {
                *tie += w;
            }
        }
        while order.len() < n {
            let Some(next) =
                (0..n).filter(|&c| !placed[c]).max_by_key(|&c| (ties[c], usize::MAX - c))
            else {
                break;
            };
            let at = self.best_insertion(&order, next);
            order.insert(at, next);
            placed[next] = true;
            for (tie, &w) in ties.iter_mut().zip(self.row(next)) {
                *tie += w;
            }
        }
        order
    }

    /// Zeng's original greedy order: like [`Self::zeng`], but each color goes
    /// to whichever end of the order it is more tied to, the nearest entries
    /// counting most. Suits some dithering patterns better than inserting
    /// anywhere.
    pub(crate) fn zeng_ends(&self) -> Vec<usize> {
        let n = self.n;
        if n < 3 {
            return (0..n).collect();
        }
        let (first, second) = self.heaviest_pair();
        let mut order = std::collections::VecDeque::from([first, second]);
        let mut placed = vec![false; n];
        let mut ties = vec![0_u64; n];
        for &p in &order {
            placed[p] = true;
            for (tie, &w) in ties.iter_mut().zip(self.row(p)) {
                *tie += w;
            }
        }
        while order.len() < n {
            let Some(next) =
                (0..n).filter(|&c| !placed[c]).max_by_key(|&c| (ties[c], usize::MAX - c))
            else {
                break;
            };
            let row = self.row(next);
            let pull = |end: &mut dyn Iterator<Item = &usize>| -> u64 {
                end.take(4).zip([8_u64, 4, 2, 1]).map(|(&p, w)| row[p] * w).sum()
            };
            if pull(&mut order.iter()) > pull(&mut order.iter().rev()) {
                order.push_front(next);
            } else {
                order.push_back(next);
            }
            placed[next] = true;
            for (tie, &w) in ties.iter_mut().zip(row) {
                *tie += w;
            }
        }
        order.into()
    }

    /// Where inserting `color` into `order` raises the cost least. Inserting
    /// at `p` costs the new color's weighted distances to every entry, plus
    /// one for each pair it separates.
    #[allow(clippy::cast_possible_wrap, reason = "costs stay far below i64::MAX")]
    fn best_insertion(&self, order: &[usize], color: usize) -> usize {
        let m = order.len();
        let row = self.row(color);
        // At p = 0 every entry k sits k + 1 away.
        let mut own: i64 =
            order.iter().enumerate().map(|(k, &e)| (k as i64 + 1) * row[e] as i64).sum();
        let mut left: i64 = 0; // weight to entries before p
        let mut right: i64 = order.iter().map(|&e| row[e] as i64).sum(); // at or after p
        let mut cross: i64 = 0; // pairs separated by inserting at p
        let (mut best, mut best_cost) = (0, i64::MAX);
        for p in 0..=m {
            if own + cross < best_cost {
                (best, best_cost) = (p, own + cross);
            }
            if p == m {
                break;
            }
            // Moving from p to p + 1: the entry at p moves to the left side.
            let entry = order[p];
            let w = row[entry] as i64;
            right -= w;
            // Entries left of p get one farther, entries right of p one nearer;
            // the entry at p stays one away.
            own += left - right;
            left += w;
            let entry_row = self.row(entry);
            cross += order[p + 1..].iter().map(|&b| entry_row[b] as i64).sum::<i64>();
            cross -= order[..p].iter().map(|&a| entry_row[a] as i64).sum::<i64>();
        }
        best
    }

    /// Improves `order` by swapping entries up to `reach` apart while that
    /// lowers the cost.
    #[allow(clippy::cast_possible_wrap, reason = "costs stay far below i64::MAX")]
    pub(crate) fn refine(&self, order: &mut [usize], reach: usize) {
        let n = order.len();
        for _ in 0..8 {
            let mut swaps = 0;
            for a in 0..n.saturating_sub(1) {
                for b in a + 1..(a + 1 + reach).min(n) {
                    let (ra, rb) = (self.row(order[a]), self.row(order[b]));
                    let mut delta = 0_i64;
                    for (i, &e) in order.iter().enumerate() {
                        if i == a || i == b {
                            continue;
                        }
                        let diff = ra[e] as i64 - rb[e] as i64;
                        let i = i as i64;
                        // Change in |pos - i| for color a moving to b and b to a.
                        let moved = (i - b as i64).abs() - (i - a as i64).abs();
                        delta += diff * moved;
                    }
                    if delta < 0 {
                        order.swap(a, b);
                        swaps += 1;
                    }
                }
            }
            if swaps < 2 {
                break;
            }
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]
mod tests {
    use super::Touches;

    /// A random-looking symmetric weight matrix.
    fn touches(n: usize, seed: u64) -> Touches {
        let mut state = seed;
        let mut weights = vec![0_u64; n * n];
        for a in 0..n {
            for b in a + 1..n {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let w = (state >> 33) % 50;
                // Sparse, like real images: most pairs never touch.
                let w = if w < 35 { 0 } else { w };
                weights[a * n + b] = w;
                weights[b * n + a] = w;
            }
        }
        Touches { n, weights }
    }

    #[test]
    fn counts_neighbors_in_rows_and_columns() {
        let mut t = Touches::new(3);
        t.add_row(&[], &[0, 1, 1]);
        t.add_row(&[0, 1, 1], &[0, 2, 1]);
        assert_eq!((t.weight(0, 1), t.weight(0, 2), t.weight(1, 2)), (1, 1, 2));
        assert_eq!((t.weight(2, 1), t.weight(1, 1)), (2, 0));
    }

    fn cost(touches: &Touches, order: &[usize]) -> u64 {
        let mut total = 0;
        for (i, &a) in order.iter().enumerate() {
            for (j, &b) in order.iter().enumerate().skip(i + 1) {
                total += touches.weight(a, b) * (j - i) as u64;
            }
        }
        total
    }

    fn is_permutation(order: &[usize], n: usize) -> bool {
        let mut seen = vec![false; n];
        order.len() == n && order.iter().all(|&i| i < n && !std::mem::replace(&mut seen[i], true))
    }

    #[test]
    fn insertion_point_is_the_cheapest() {
        let t = touches(12, 7);
        let order: Vec<usize> = vec![3, 0, 7, 1, 9, 4];
        for color in [2, 5, 6, 8, 10, 11] {
            let costs: Vec<u64> = (0..=order.len())
                .map(|p| {
                    let mut trial = order.clone();
                    trial.insert(p, color);
                    cost(&t, &trial)
                })
                .collect();
            let best = t.best_insertion(&order, color);
            assert_eq!(costs[best], *costs.iter().min().unwrap(), "color {color}");
        }
    }

    #[test]
    fn orders_are_permutations_and_refining_never_costs_more() {
        for (n, seed) in [(1, 1), (2, 2), (3, 3), (17, 4), (64, 5), (256, 6)] {
            let t = touches(n, seed);
            assert!(is_permutation(&t.zeng_ends(), n), "{n} colors, ends");
            let mut order = t.zeng();
            assert!(is_permutation(&order, n), "{n} colors");
            let before = cost(&t, &order);
            t.refine(&mut order, 16);
            assert!(is_permutation(&order, n), "{n} colors, refined");
            assert!(cost(&t, &order) <= before, "{n} colors");
        }
    }

    #[test]
    fn ordering_beats_a_shuffled_palette() {
        let t = touches(64, 9);
        let mut order = t.zeng();
        t.refine(&mut order, 16);
        let shuffled: Vec<usize> = (0..64).map(|i| (i * 37) % 64).collect();
        assert!(cost(&t, &order) < cost(&t, &shuffled));
    }
}
