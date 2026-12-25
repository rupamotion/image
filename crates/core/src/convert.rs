//! Pixel format conversion. Every pixel goes through 16-bit RGBA, which holds
//! every 8- and 16-bit format exactly, so widening is lossless and an 8 → 16 → 8
//! round trip returns the original bytes. The common 8-bit conversions take a
//! shorter way to the same result.

use crate::{Image, Limits, PixelFormat, Result, buffer};

/// One pixel as 16-bit straight RGBA.
type Rgba16 = [u16; 4];

const OPAQUE: u16 = u16::MAX;

impl Image {
    /// Returns a copy of the image in another pixel format.
    ///
    /// - Widening (8 → 16 bit, gray → RGB, adding alpha) is lossless.
    /// - 16 → 8 bit rounds to the nearest value.
    /// - RGB → gray uses Rec. 601 luma weights.
    /// - Dropping alpha discards it; pixels are not composited over a background.
    /// - Float samples are clamped to 0..=1.
    /// - The color profile is copied as it is.
    ///
    /// # Errors
    ///
    /// Fails if the new buffer breaks `limits` or cannot be allocated.
    pub fn to_pixel_format(&self, target: PixelFormat, limits: &Limits) -> Result<Self> {
        // Check before copying: these limits may be stricter than the image's.
        limits.buffer_len(self.width(), self.height(), target)?;
        let mut out = if self.pixel_format() == target {
            Self::from_raw(self.width(), self.height(), target, copy(self.data())?, limits)?
        } else {
            let mut out = Self::new(self.width(), self.height(), target, limits)?;
            if !convert_common(self.pixel_format(), self.data(), target, out.data_mut()) {
                convert_any(self.pixel_format(), self.data(), target, out.data_mut());
            }
            out
        };
        out.set_color_profile(self.color_profile().map(copy).transpose()?);
        Ok(out)
    }

    /// Whether any pixel is not fully opaque. Always `false` without an alpha channel.
    #[must_use]
    pub fn has_transparency(&self) -> bool {
        self.pixel_format().has_alpha() && self.pixels16().any(|[_, _, _, a]| a != OPAQUE)
    }

    /// Whether every pixel has equal red, green and blue. Always `true` for gray formats.
    #[must_use]
    pub fn is_grayscale(&self) -> bool {
        self.pixel_format().channels() <= 2 || self.pixels16().all(|[r, g, b, _]| r == g && g == b)
    }

    /// Whether both images have the same size and the same pixels, compared as
    /// 16-bit RGBA so that different layouts of equal pixels match.
    #[must_use]
    pub fn same_pixels(&self, other: &Self) -> bool {
        self.width() == other.width()
            && self.height() == other.height()
            && self.pixels16().eq(other.pixels16())
    }

    fn pixels16(&self) -> impl Iterator<Item = Rgba16> + '_ {
        let format = self.pixel_format();
        self.data()
            .chunks_exact(usize::from(format.bytes_per_pixel()))
            .map(move |pixel| load(format, pixel))
    }
}

fn copy(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = buffer::try_with_capacity(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(out)
}

/// Converts between any two formats, pixel by pixel.
fn convert_any(source: PixelFormat, src: &[u8], target: PixelFormat, dst: &mut [u8]) {
    let src = src.chunks_exact(usize::from(source.bytes_per_pixel()));
    let dst = dst.chunks_exact_mut(usize::from(target.bytes_per_pixel()));
    for (src, dst) in src.zip(dst) {
        store(target, load(source, src), dst);
    }
}

/// Converts between the 8-bit formats that images mostly come in, without the
/// detour through 16 bits: it returns the original bytes, except for RGB to
/// gray. Returns false for other pairs, leaving `dst` as it is.
fn convert_common(source: PixelFormat, src: &[u8], target: PixelFormat, dst: &mut [u8]) -> bool {
    use PixelFormat::{Gray8, GrayAlpha8, Rgb8, Rgba8};
    const A: u8 = u8::MAX;
    let gray = |r, g, b| narrow(luma(widen(r), widen(g), widen(b)));
    match (source, target) {
        (Gray8, GrayAlpha8) => map(src, dst, |[v]| [v, A]),
        (Gray8, Rgb8) => map(src, dst, |[v]| [v, v, v]),
        (Gray8, Rgba8) => map(src, dst, |[v]| [v, v, v, A]),
        (GrayAlpha8, Gray8) => map(src, dst, |[v, _]| [v]),
        (GrayAlpha8, Rgb8) => map(src, dst, |[v, _]| [v, v, v]),
        (GrayAlpha8, Rgba8) => map(src, dst, |[v, a]| [v, v, v, a]),
        (Rgb8, Gray8) => map(src, dst, |[r, g, b]| [gray(r, g, b)]),
        (Rgb8, GrayAlpha8) => map(src, dst, |[r, g, b]| [gray(r, g, b), A]),
        (Rgb8, Rgba8) => map(src, dst, |[r, g, b]| [r, g, b, A]),
        (Rgba8, Gray8) => map(src, dst, |[r, g, b, _]| [gray(r, g, b)]),
        (Rgba8, GrayAlpha8) => map(src, dst, |[r, g, b, a]| [gray(r, g, b), a]),
        (Rgba8, Rgb8) => map(src, dst, |[r, g, b, _]| [r, g, b]),
        _ => return false,
    }
    true
}

fn map<const N: usize, const M: usize>(src: &[u8], dst: &mut [u8], f: impl Fn([u8; N]) -> [u8; M]) {
    for (src, dst) in src.as_chunks::<N>().0.iter().zip(dst.as_chunks_mut::<M>().0) {
        *dst = f(*src);
    }
}

/// 8 → 16 bit: `v * 257`, which maps 0 → 0 and 255 → 65535 exactly.
const fn widen(value: u8) -> u16 {
    u16::from_be_bytes([value, value])
}

/// 16 → 8 bit, rounded to nearest. Inverse of [`widen`].
#[allow(clippy::arithmetic_side_effects, reason = "u16 + 128 fits in u32")]
fn narrow(value: u16) -> u8 {
    u8::try_from((u32::from(value) + 128) / 257).unwrap_or(u8::MAX)
}

/// Rec. 601 luma in 8.8 fixed point; the weights sum to 256.
#[allow(clippy::arithmetic_side_effects, reason = "at most 256 × 65535 + 128, fits in u32")]
fn luma(r: u16, g: u16, b: u16) -> u16 {
    let y = (77 * u32::from(r) + 150 * u32::from(g) + 29 * u32::from(b) + 128) >> 8;
    u16::try_from(y).unwrap_or(u16::MAX)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=65535 first; NaN casts to 0"
)]
fn from_f32(value: f32) -> u16 {
    (value.clamp(0.0, 1.0) * 65535.0).round() as u16
}

#[allow(clippy::arithmetic_side_effects, reason = "float division by a non-zero constant")]
fn to_f32(value: u16) -> f32 {
    f32::from(value) / 65535.0
}

fn load(format: PixelFormat, pixel: &[u8]) -> Rgba16 {
    match (format, pixel) {
        (PixelFormat::Gray8, &[g]) => {
            let g = widen(g);
            [g, g, g, OPAQUE]
        }
        (PixelFormat::GrayAlpha8, &[g, a]) => {
            let g = widen(g);
            [g, g, g, widen(a)]
        }
        (PixelFormat::Rgb8, &[r, g, b]) => [widen(r), widen(g), widen(b), OPAQUE],
        (PixelFormat::Rgba8, &[r, g, b, a]) => [widen(r), widen(g), widen(b), widen(a)],
        (PixelFormat::Gray16, &[g0, g1]) => {
            let g = u16::from_ne_bytes([g0, g1]);
            [g, g, g, OPAQUE]
        }
        (PixelFormat::GrayAlpha16, &[g0, g1, a0, a1]) => {
            let g = u16::from_ne_bytes([g0, g1]);
            [g, g, g, u16::from_ne_bytes([a0, a1])]
        }
        (PixelFormat::Rgb16, &[r0, r1, g0, g1, b0, b1]) => [
            u16::from_ne_bytes([r0, r1]),
            u16::from_ne_bytes([g0, g1]),
            u16::from_ne_bytes([b0, b1]),
            OPAQUE,
        ],
        (PixelFormat::Rgba16, &[r0, r1, g0, g1, b0, b1, a0, a1]) => [
            u16::from_ne_bytes([r0, r1]),
            u16::from_ne_bytes([g0, g1]),
            u16::from_ne_bytes([b0, b1]),
            u16::from_ne_bytes([a0, a1]),
        ],
        (PixelFormat::RgbF32 | PixelFormat::RgbaF32, _) => {
            let mut rgba = [0, 0, 0, OPAQUE];
            for (dst, sample) in rgba.iter_mut().zip(pixel.as_chunks::<4>().0) {
                *dst = from_f32(f32::from_ne_bytes(*sample));
            }
            rgba
        }
        // Not reachable: chunk sizes always match the pixel format.
        _ => [0, 0, 0, OPAQUE],
    }
}

fn store(format: PixelFormat, [r, g, b, a]: Rgba16, dst: &mut [u8]) {
    match format {
        PixelFormat::Gray8 => put(dst, &[narrow(luma(r, g, b))]),
        PixelFormat::GrayAlpha8 => put(dst, &[narrow(luma(r, g, b)), narrow(a)]),
        PixelFormat::Rgb8 => put(dst, &[narrow(r), narrow(g), narrow(b)]),
        PixelFormat::Rgba8 => put(dst, &[narrow(r), narrow(g), narrow(b), narrow(a)]),
        PixelFormat::Gray16 => put_u16(dst, &[luma(r, g, b)]),
        PixelFormat::GrayAlpha16 => put_u16(dst, &[luma(r, g, b), a]),
        PixelFormat::Rgb16 => put_u16(dst, &[r, g, b]),
        PixelFormat::Rgba16 => put_u16(dst, &[r, g, b, a]),
        PixelFormat::RgbF32 => put_f32(dst, &[r, g, b]),
        PixelFormat::RgbaF32 => put_f32(dst, &[r, g, b, a]),
    }
}

fn put(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d = *s;
    }
}

fn put_u16(dst: &mut [u8], src: &[u16]) {
    for (d, s) in dst.as_chunks_mut::<2>().0.iter_mut().zip(src) {
        put(d, &s.to_ne_bytes());
    }
}

fn put_f32(dst: &mut [u8], src: &[u16]) {
    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
        put(d, &to_f32(*s).to_ne_bytes());
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::{convert_any, convert_common, narrow, widen};
    use crate::{Image, Limits, PixelFormat};

    fn image(format: PixelFormat, data: Vec<u8>) -> Image {
        let pixels = u32::try_from(data.len() / usize::from(format.bytes_per_pixel())).unwrap();
        Image::from_raw(pixels, 1, format, data, &Limits::default()).unwrap()
    }

    #[test]
    fn widen_and_narrow_round_trip_every_value() {
        for value in 0..=u8::MAX {
            assert_eq!(narrow(widen(value)), value);
        }
        assert_eq!(widen(255), u16::MAX);
        assert_eq!(narrow(128), 0);
        assert_eq!(narrow(129), 1);
    }

    #[test]
    fn eight_to_sixteen_and_back_is_lossless() {
        let data: Vec<u8> = (0..=255).collect();
        let original = image(PixelFormat::Rgba8, data);
        let wide = original.to_pixel_format(PixelFormat::Rgba16, &Limits::default()).unwrap();
        let back = wide.to_pixel_format(PixelFormat::Rgba8, &Limits::default()).unwrap();
        assert_eq!(back, original);
    }

    #[test]
    fn converts_between_gray_and_color() {
        let gray = image(PixelFormat::Gray8, vec![0, 128, 255]);
        let rgb = gray.to_pixel_format(PixelFormat::Rgb8, &Limits::default()).unwrap();
        assert_eq!(rgb.data(), &[0, 0, 0, 128, 128, 128, 255, 255, 255]);
        let back = rgb.to_pixel_format(PixelFormat::Gray8, &Limits::default()).unwrap();
        assert_eq!(back, gray);

        let red = image(PixelFormat::Rgb8, vec![255, 0, 0]);
        let luma = red.to_pixel_format(PixelFormat::Gray8, &Limits::default()).unwrap();
        assert_eq!(luma.data(), &[77]);
    }

    #[test]
    fn adds_opaque_alpha_and_drops_alpha() {
        let rgb = image(PixelFormat::Rgb8, vec![1, 2, 3]);
        let rgba = rgb.to_pixel_format(PixelFormat::Rgba8, &Limits::default()).unwrap();
        assert_eq!(rgba.data(), &[1, 2, 3, 255]);
        let half = image(PixelFormat::Rgba8, vec![1, 2, 3, 128]);
        let dropped = half.to_pixel_format(PixelFormat::Rgb8, &Limits::default()).unwrap();
        assert_eq!(dropped.data(), &[1, 2, 3]);
    }

    #[test]
    fn converts_float_with_clamping() {
        let samples = [2.0_f32, -1.0, 0.5, f32::NAN];
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_ne_bytes()).collect();
        let float = image(PixelFormat::RgbaF32, data);
        let rgba = float.to_pixel_format(PixelFormat::Rgba8, &Limits::default()).unwrap();
        assert_eq!(rgba.data(), &[255, 0, 128, 0]);
    }

    #[test]
    fn detects_transparency_and_grayscale() {
        assert!(!image(PixelFormat::Rgba8, vec![1, 1, 1, 255]).has_transparency());
        assert!(image(PixelFormat::Rgba8, vec![1, 1, 1, 254]).has_transparency());
        assert!(!image(PixelFormat::Rgb8, vec![1, 1, 1]).has_transparency());
        assert!(image(PixelFormat::Rgb8, vec![9, 9, 9, 4, 4, 4]).is_grayscale());
        assert!(!image(PixelFormat::Rgb8, vec![9, 9, 9, 4, 5, 4]).is_grayscale());
        assert!(image(PixelFormat::GrayAlpha8, vec![9, 0]).is_grayscale());
    }

    #[test]
    fn compares_pixels_across_layouts() {
        let gray = image(PixelFormat::Gray8, vec![0, 128]);
        let rgba = image(PixelFormat::Rgba8, vec![0, 0, 0, 255, 128, 128, 128, 255]);
        assert!(gray.same_pixels(&rgba));
        let different = image(PixelFormat::Rgba8, vec![0, 0, 0, 255, 128, 128, 128, 254]);
        assert!(!gray.same_pixels(&different));
        assert!(!gray.same_pixels(&image(PixelFormat::Gray8, vec![0])));
    }

    #[test]
    fn shortcuts_match_the_general_conversion() {
        const FORMATS: [PixelFormat; 4] =
            [PixelFormat::Gray8, PixelFormat::GrayAlpha8, PixelFormat::Rgb8, PixelFormat::Rgba8];
        // Every value in every channel, against pseudo-random others.
        let mut seed = 7_u32;
        let bytes: Vec<u8> = (0..256 * 4 * 3 * 4_u32)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                if i % 5 == 0 { u8::try_from(i / 5 % 256).unwrap() } else { seed.to_be_bytes()[0] }
            })
            .collect();
        for source in FORMATS {
            let original = image(source, bytes.clone());
            for target in FORMATS {
                let pixels = bytes.len() / usize::from(source.bytes_per_pixel());
                let mut general = vec![0; pixels * usize::from(target.bytes_per_pixel())];
                convert_any(source, &bytes, target, &mut general);
                let converted = original.to_pixel_format(target, &Limits::default()).unwrap();
                assert_eq!(converted.data(), general, "{source:?} to {target:?}");
                let taken = convert_common(source, &bytes, target, &mut general);
                assert_eq!(taken, source != target, "{source:?} to {target:?}");
            }
        }
    }

    #[test]
    fn copying_respects_limits() {
        let limits = Limits { max_alloc_bytes: 2, ..Limits::default() };
        let gray = image(PixelFormat::Gray8, vec![0, 0, 0]);
        assert!(gray.to_pixel_format(PixelFormat::Gray8, &limits).is_err());
    }

    #[test]
    fn respects_limits_when_widening() {
        let limits = Limits { max_alloc_bytes: 3, ..Limits::default() };
        let gray = image(PixelFormat::Gray8, vec![0, 0, 0]);
        assert!(gray.to_pixel_format(PixelFormat::Rgb8, &limits).is_err());
    }
}
