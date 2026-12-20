//! Tuning harness, run by hand: `TUNE_REF=<dir of mozjpeg files> cargo test
//! --release -p rupamotion-image-jpeg tune -- --ignored --nocapture`.
//! Encodes the Kodak photographs of the real corpus at several qualities and
//! prints the BD-rate against reference files: the mean size difference at
//! equal SSIM, negative when ours are smaller.

#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    clippy::print_stderr,
    reason = "a hand-run harness"
)]

use std::path::PathBuf;

use rupamotion_image_core::{Image, Limits};
use rupamotion_image_metrics::{psnr, ssim};

use crate::{Options, decode, encode};

/// (total bytes, mean SSIM, mean PSNR) per point of a curve.
type Curve = Vec<(f64, f64, f64)>;

fn photos() -> Vec<(String, Image)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/photo");
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    // TUNE_SET: "train" (odd photos), "test" (even) or all.
    let set = std::env::var("TUNE_SET").unwrap_or_default();
    paths
        .iter()
        .enumerate()
        .filter(|(i, _)| match set.as_str() {
            "train" => i % 2 == 0,
            "test" => i % 2 == 1,
            _ => true,
        })
        .map(|(_, p)| p)
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let image =
                rupamotion_image_png::decode(&std::fs::read(p).unwrap(), &Limits::default())
                    .unwrap();
            (name, image)
        })
        .collect()
}

/// Scores of `files[i]` against `photos[i]`, on all cores.
fn score(photos: &[(String, Image)], files: &[Vec<u8>]) -> (f64, f64, f64) {
    let results: Vec<(f64, f64)> = std::thread::scope(|scope| {
        let handles: Vec<_> = photos
            .iter()
            .zip(files)
            .map(|((_, original), file)| {
                scope.spawn(move || {
                    let decoded = decode(file, &Limits::default()).unwrap();
                    (ssim(original, &decoded).unwrap(), psnr(original, &decoded).unwrap())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let bytes: usize = files.iter().map(Vec::len).sum();
    let n = results.len() as f64;
    (
        bytes as f64,
        results.iter().map(|r| r.0).sum::<f64>() / n,
        results.iter().map(|r| r.1).sum::<f64>() / n,
    )
}

/// Our curve at `qualities`.
fn ours(photos: &[(String, Image)], qualities: &[u8]) -> Curve {
    qualities
        .iter()
        .map(|&q| {
            let files: Vec<Vec<u8>> = std::thread::scope(|scope| {
                let handles: Vec<_> = photos
                    .iter()
                    .map(|(_, image)| {
                        scope.spawn(move || encode(image, &Options::with_quality(q)).unwrap())
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            score(photos, &files)
        })
        .collect()
}

/// The reference curve from files named `<prefix>-<photo>-<quality>.jpg`.
fn reference(photos: &[(String, Image)], dir: &str, prefix: &str, qualities: &[u8]) -> Curve {
    qualities
        .iter()
        .map(|q| {
            let files: Vec<Vec<u8>> = photos
                .iter()
                .map(|(name, _)| std::fs::read(format!("{dir}/{prefix}-{name}-{q}.jpg")).unwrap())
                .collect();
            score(photos, &files)
        })
        .collect()
}

/// ln(bytes) at quality score `s` on a curve sorted by score, by linear
/// interpolation; `None` outside it.
fn log_bytes_at(curve: &[(f64, f64)], s: f64) -> Option<f64> {
    curve.windows(2).find(|w| w[0].1 <= s && s <= w[1].1).map(|w| {
        let t = if w[1].1 > w[0].1 { (s - w[0].1) / (w[1].1 - w[0].1) } else { 0.0 };
        w[0].0.ln() * (1.0 - t) + w[1].0.ln() * t
    })
}

/// Mean size difference of `a` against `b` over their common score range, in
/// percent, with the score taken from `pick` (SSIM or PSNR).
fn bd_rate(a: &Curve, b: &Curve, pick: fn(&(f64, f64, f64)) -> f64) -> f64 {
    let to = |c: &Curve| {
        let mut v: Vec<(f64, f64)> = c.iter().map(|p| (p.0, pick(p))).collect();
        v.sort_by(|x, y| x.1.total_cmp(&y.1));
        v
    };
    let (a, b) = (to(a), to(b));
    let low = a[0].1.max(b[0].1);
    let high = a[a.len() - 1].1.min(b[b.len() - 1].1);
    let steps = 200;
    let mut sum = 0.0;
    let mut n = 0;
    for i in 0..=steps {
        let s = low + (high - low) * f64::from(i) / f64::from(steps);
        if let (Some(x), Some(y)) = (log_bytes_at(&a, s), log_bytes_at(&b, s)) {
            sum += x - y;
            n += 1;
        }
    }
    ((sum / f64::from(n.max(1))).exp() - 1.0) * 100.0
}

#[test]
#[ignore = "hand-run tuning harness"]
fn tune() {
    let photos = photos();
    let dir = std::env::var("TUNE_REF").unwrap();
    let reference_qualities = [50, 60, 70, 80, 90];
    let moz = reference(&photos, &dir, "moz", &reference_qualities);
    let turbo = reference(&photos, &dir, "turbo", &reference_qualities);
    let qualities: Vec<u8> = std::env::var("TUNE_Q").map_or_else(
        |_| (35..=95).step_by(5).collect(),
        |v| v.split(',').filter_map(|q| q.parse().ok()).collect(),
    );
    let mine = ours(&photos, &qualities);
    if std::env::var_os("TUNE_QUIET").is_none() {
        for (q, p) in qualities.iter().zip(&mine) {
            eprintln!("ours q{q}: {:.0} bytes SSIM {:.5} PSNR {:.3}", p.0, p.1, p.2);
        }
        for (q, p) in reference_qualities.iter().zip(&moz) {
            eprintln!("moz  q{q}: {:.0} bytes SSIM {:.5} PSNR {:.3}", p.0, p.1, p.2);
        }
    }
    eprintln!("SCORE {:.3} {:.3}", bd_rate(&mine, &moz, |p| p.1), bd_rate(&mine, &moz, |p| p.2));
    eprintln!(
        "BD-rate vs mozjpeg: SSIM {:+.2}%  PSNR {:+.2}%;  vs libjpeg-turbo: SSIM {:+.2}%  PSNR {:+.2}%",
        bd_rate(&mine, &moz, |p| p.1),
        bd_rate(&mine, &moz, |p| p.2),
        bd_rate(&mine, &turbo, |p| p.1),
        bd_rate(&mine, &turbo, |p| p.2),
    );
}

/// Prints, for each reference quality, the internal quality (IJG scale on our
/// tables) that gives the same mean SSIM: the points of `quant::QUALITY_MAP`.
#[test]
#[ignore = "hand-run tuning harness"]
fn calibrate() {
    let photos = photos();
    let dir = std::env::var("TUNE_REF").unwrap();
    let reference_qualities = [10, 20, 30, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100];
    let moz = reference(&photos, &dir, "moz", &reference_qualities);
    let internal: Vec<u8> = (2..=100).step_by(2).collect();
    let mine: Vec<(f64, f64, f64)> = internal
        .iter()
        .map(|&q| {
            let files: Vec<Vec<u8>> = std::thread::scope(|scope| {
                let handles: Vec<_> = photos
                    .iter()
                    .map(|(_, image)| {
                        scope.spawn(move || crate::encode::encode_internal(image, q).unwrap())
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            score(&photos, &files)
        })
        .collect();
    for (q, m) in reference_qualities.iter().zip(&moz) {
        let at =
            mine.windows(2).zip(internal.windows(2)).find(|(w, _)| w[0].1 <= m.1 && m.1 <= w[1].1);
        let point = at.map_or(f64::NAN, |(w, qs)| {
            let t = (m.1 - w[0].1) / (w[1].1 - w[0].1);
            f64::from(qs[0]) + t * f64::from(qs[1] - qs[0])
        });
        eprintln!("CAL {q} {point:.2} (moz SSIM {:.5}, {:.0} bytes)", m.1, m.0);
    }
}

/// Optimizes every JPEG in `LOSSLESS_DIR` losslessly and reports savings,
/// files returned unchanged, and any whose pixels would change.
#[test]
#[ignore = "hand-run tuning harness"]
fn lossless() {
    let dir = std::env::var("LOSSLESS_DIR").unwrap();
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    let (mut before, mut after) = (0_usize, 0_usize);
    for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "jpg")) {
        let bytes = std::fs::read(path).unwrap();
        let start = std::time::Instant::now();
        let reader = crate::coefficients::read(&bytes, &Limits::default())
            .map(|_| ())
            .map_err(|e| e.to_string());
        let out = crate::optimize_lossless(
            &bytes,
            rupamotion_image_core::Effort::Default,
            false,
            &Limits::default(),
        );
        let name = path.file_name().unwrap().to_string_lossy();
        match out {
            Ok(out) => {
                let same = decode(&out, &Limits::default()).unwrap()
                    == decode(&bytes, &Limits::default()).unwrap();
                before += bytes.len();
                after += out.len();
                eprintln!(
                    "{name:32} {:8} -> {:8} {:+6.2}% {:4}ms {}{}",
                    bytes.len(),
                    out.len(),
                    (out.len() as f64 / bytes.len() as f64 - 1.0) * 100.0,
                    start.elapsed().as_millis(),
                    if out == bytes { "UNCHANGED " } else { "" },
                    if same { "" } else { "PIXELS DIFFER" },
                );
                if let Err(e) = reader {
                    eprintln!("    reader: {e}");
                }
            }
            Err(e) => eprintln!("{name:32} error {e}"),
        }
    }
    eprintln!("TOTAL {before} -> {after} ({:+.2}%)", (after as f64 / before as f64 - 1.0) * 100.0);
}
