//! Quantization tables: the example tables of ITU T.81 Annex K.1, scaled by
//! quality the way the IJG library does, so quality numbers mean what they
//! mean in most JPEG tools.

/// Annex K luminance table, row-major.
const LUMA: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

/// Annex K chrominance table, row-major.
const CHROMA: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// The luminance and chrominance tables for `quality` (1 to 100; values out
/// of range are clamped), row-major, each entry from 1 to 255 so that they
/// fit baseline JPEG.
pub(crate) fn tables(quality: u8) -> [[u16; 64]; 2] {
    let quality = u32::from(quality.clamp(1, 100));
    let scale = if quality < 50 { 5000 / quality } else { 200 - 2 * quality };
    [LUMA, CHROMA].map(|base| {
        base.map(|q| {
            let scaled = (u32::from(q) * scale + 50) / 100;
            u16::try_from(scaled.clamp(1, 255)).unwrap_or(255)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{LUMA, tables};

    #[test]
    fn scales_like_ijg() {
        assert_eq!(tables(50)[0], LUMA);
        assert!(tables(100)[0].iter().all(|&q| q == 1));
        assert!(tables(1)[1].iter().all(|&q| q == 255));
        // Higher quality never quantizes more coarsely.
        for q in 1..100 {
            let (a, b) = (tables(q), tables(q + 1));
            assert!(a[0].iter().zip(&b[0]).all(|(x, y)| x >= y), "quality {q}");
        }
    }
}
