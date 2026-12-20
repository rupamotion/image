//! The forward 8×8 discrete cosine transform of JPEG (ITU T.81 §A.3.3).

/// Zigzag scan order: entry `k` is the natural (row-major) index of the
/// `k`-th coefficient.
pub(crate) const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// `C(u)/2 · cos((2x + 1)uπ/16)`, by `[u][x]`: one dimension of the transform.
fn basis() -> [[f32; 8]; 8] {
    let mut table = [[0.0; 8]; 8];
    for (u, row) in (0_u8..).zip(&mut table) {
        let scale = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 / 2.0 } else { 0.5 };
        for (x, value) in (0_u8..).zip(row.iter_mut()) {
            let angle = f32::from(2 * x + 1) * f32::from(u) * std::f32::consts::PI / 16.0;
            *value = scale * angle.cos();
        }
    }
    table
}

/// The forward transform of one block, made once: `F = B · f · Bᵀ`.
pub(crate) struct Dct {
    basis: [[f32; 8]; 8],
}

impl Dct {
    pub(crate) fn new() -> Self {
        Self { basis: basis() }
    }

    /// Transforms level-shifted samples (row-major) into coefficients in the
    /// natural order, scaled as T.81 defines them.
    pub(crate) fn forward(&self, block: &[f32; 64]) -> [f32; 64] {
        let rows = block.as_chunks::<8>().0;
        // Along rows: temp[y][u] = Σx B[u][x] f[y][x].
        let mut temp = [[0.0_f32; 8]; 8];
        for (row, out) in rows.iter().zip(&mut temp) {
            for (b, value) in self.basis.iter().zip(out.iter_mut()) {
                *value = b.iter().zip(row).map(|(c, s)| c * s).sum();
            }
        }
        // Along columns: F[v][u] = Σy B[v][y] temp[y][u].
        let mut out = [0.0_f32; 64];
        for (b, line) in self.basis.iter().zip(out.as_chunks_mut::<8>().0) {
            for (u, value) in line.iter_mut().enumerate() {
                *value =
                    b.iter().zip(&temp).map(|(c, t)| c * t.get(u).copied().unwrap_or(0.0)).sum();
            }
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, reason = "small test values")]
mod tests {
    use super::{Dct, ZIGZAG};

    #[test]
    fn zigzag_visits_every_coefficient_once() {
        let mut seen = [false; 64];
        for &i in &ZIGZAG {
            assert!(!std::mem::replace(&mut seen[i], true));
        }
    }

    #[test]
    fn transforms_flat_and_ramp_blocks() {
        let dct = Dct::new();
        // A flat block has only a DC coefficient: 8 × the sample value.
        let flat = dct.forward(&[10.0; 64]);
        assert!((flat[0] - 80.0).abs() < 1e-3);
        assert!(flat[1..].iter().all(|c| c.abs() < 1e-3));
        // A horizontal ramp has energy in the first row only.
        let mut ramp = [0.0; 64];
        for (i, s) in ramp.iter_mut().enumerate() {
            *s = (i % 8) as f32;
        }
        let coefficients = dct.forward(&ramp);
        assert!(coefficients[1].abs() > 1.0);
        assert!(coefficients[8..].iter().all(|c| c.abs() < 1e-3));
    }

    #[test]
    fn preserves_energy() {
        // With T.81's scaling the transform is orthonormal: Σf² = ΣF².
        let dct = Dct::new();
        let mut block = [0.0; 64];
        for (i, s) in block.iter_mut().enumerate() {
            *s = ((i * 37) % 255) as f32 - 128.0;
        }
        let f = dct.forward(&block);
        let energy: f32 = block.iter().map(|s| s * s).sum();
        let coefficient_energy: f32 = f.iter().map(|c| c * c).sum();
        assert!((energy - coefficient_energy).abs() / energy < 1e-4);
    }
}
