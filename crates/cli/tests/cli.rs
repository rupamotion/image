//! End-to-end tests that run the real `rupa-image` binary.

#![allow(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers should fail loudly"
)]

use std::path::PathBuf;
use std::process::{Command, Output};

fn rupa_image(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rupa-image")).args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// A file in a fresh per-test directory, removed when dropped.
struct TempFile(PathBuf);

impl TempFile {
    fn new(test: &str, name: &str, contents: &[u8]) -> Self {
        let dir =
            std::env::temp_dir().join(format!("rupa-image-test-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

#[test]
fn prints_version() {
    let output = rupa_image(&["--version"]);
    assert!(output.status.success());
    assert_eq!(stdout(&output), format!("rupa-image {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn lists_formats_as_json() {
    let output = rupa_image(&["formats", "--json"]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.starts_with("[{\"id\":\"png\""), "{text}");
    assert!(text.trim_end().ends_with(']'), "{text}");
}

#[test]
fn detects_file_format() {
    let file = TempFile::new("detect", "pixel.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR");
    let output = rupa_image(&["info", file.path()]);
    assert!(output.status.success());
    assert!(stdout(&output).ends_with(": PNG, 16 B\n"), "{}", stdout(&output));
}

#[test]
fn reports_missing_file_and_fails() {
    let output = rupa_image(&["info", "--json", "does-not-exist.png"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout(&output).contains("\"error\":"), "{}", stdout(&output));
}

#[test]
fn rejects_unknown_command_with_usage_code() {
    let output = rupa_image(&["explode"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown command"));
}

/// A fresh directory removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("rupa-image-conv-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PPM: &[u8] = b"P6\n2 1\n255\n\x01\x02\x03\xfa\xfb\xfc";

#[test]
fn converts_through_every_format_and_back() {
    let dir = TempDir::new("chain");
    std::fs::write(dir.path("start.ppm"), PPM).unwrap();
    let steps =
        [("start.ppm", "a.qoi"), ("a.qoi", "b.bmp"), ("b.bmp", "c.tga"), ("c.tga", "end.ppm")];
    for (from, to) in steps {
        let output = rupa_image(&["convert", &dir.path(from), "-o", &dir.path(to)]);
        assert!(
            output.status.success(),
            "{from} -> {to}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_eq!(std::fs::read(dir.path("end.ppm")).unwrap(), PPM);
}

#[test]
fn converts_many_files_into_a_directory_as_json() {
    let dir = TempDir::new("many");
    std::fs::write(dir.path("one.ppm"), PPM).unwrap();
    std::fs::write(dir.path("two.ppm"), PPM).unwrap();
    let out_dir = dir.path("out");
    let output = rupa_image(&[
        "convert",
        &dir.path("one.ppm"),
        &dir.path("two.ppm"),
        "--to",
        "qoi",
        "-d",
        &out_dir,
        "--json",
    ]);
    assert!(output.status.success());
    let text = stdout(&output);
    assert!(text.contains("\"to\":\"qoi\"") && text.contains("\"width\":2"), "{text}");
    assert!(std::fs::read(dir.path("out/one.qoi")).unwrap().starts_with(b"qoif"));
    assert!(std::fs::read(dir.path("out/two.qoi")).unwrap().starts_with(b"qoif"));
}

#[test]
fn refuses_to_overwrite_without_force() {
    let dir = TempDir::new("force");
    std::fs::write(dir.path("in.ppm"), PPM).unwrap();
    std::fs::write(dir.path("out.qoi"), b"keep me").unwrap();
    let output = rupa_image(&["convert", &dir.path("in.ppm"), "-o", &dir.path("out.qoi")]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read(dir.path("out.qoi")).unwrap(), b"keep me");
    let output =
        rupa_image(&["convert", &dir.path("in.ppm"), "-o", &dir.path("out.qoi"), "--force"]);
    assert!(output.status.success());
    assert!(std::fs::read(dir.path("out.qoi")).unwrap().starts_with(b"qoif"));
    // Never overwrites the input, even with --force.
    let output =
        rupa_image(&["convert", &dir.path("in.ppm"), "-o", &dir.path("in.ppm"), "--force"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read(dir.path("in.ppm")).unwrap(), PPM);
}

#[test]
fn reports_unreadable_input_without_writing() {
    let dir = TempDir::new("bad");
    std::fs::write(dir.path("bad.bmp"), b"BM this is not a bitmap").unwrap();
    let output = rupa_image(&["convert", &dir.path("bad.bmp"), "--to", "qoi"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("bad.bmp"));
    assert!(!std::path::Path::new(&dir.path("bad.qoi")).exists());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 { crc >> 1 } else { 0xEDB8_8320 ^ (crc >> 1) };
        }
    }
    !crc
}

/// A deliberately wasteful PNG: 32x32 RGB of one color, stored without
/// compression, plus a text chunk.
fn bloated_png() -> Vec<u8> {
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut raw = Vec::new();
    for _ in 0..32 {
        raw.push(0); // filter: none
        raw.extend([200, 100, 50].repeat(32));
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    let len = u16::try_from(raw.len()).unwrap();
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &[0, 0, 0, 32, 0, 0, 0, 32, 8, 2, 0, 0, 0]);
    chunk(&mut png, b"tEXt", b"Comment\0made by a test");
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

#[test]
fn optimizes_png_in_place_and_reports_when_already_optimal() {
    let dir = TempDir::new("optimize");
    let original = bloated_png();
    std::fs::write(dir.path("big.png"), &original).unwrap();

    let output = rupa_image(&["optimize", &dir.path("big.png"), "--in-place", "--json"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(stdout(&output).contains("\"unchanged\":false"), "{}", stdout(&output));
    let optimized = std::fs::read(dir.path("big.png")).unwrap();
    assert!(optimized.len() * 10 < original.len(), "{} vs {}", optimized.len(), original.len());
    assert!(!optimized.windows(4).any(|w| w == b"tEXt"), "metadata is stripped by default");

    // A second run finds nothing to gain and leaves the file alone.
    let output = rupa_image(&["optimize", &dir.path("big.png"), "--in-place"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("already optimal"), "{}", stdout(&output));
    assert_eq!(std::fs::read(dir.path("big.png")).unwrap(), optimized);

    // The pixels are unchanged: both decode to the same PPM.
    std::fs::write(dir.path("original.png"), &original).unwrap();
    for name in ["original", "big"] {
        let ppm = dir.path(&format!("{name}.ppm"));
        let output = rupa_image(&["convert", &dir.path(&format!("{name}.png")), "-o", &ppm]);
        assert!(output.status.success());
    }
    assert_eq!(
        std::fs::read(dir.path("original.ppm")).unwrap(),
        std::fs::read(dir.path("big.ppm")).unwrap()
    );
}

#[test]
fn optimize_keeps_metadata_on_request_and_writes_elsewhere() {
    let dir = TempDir::new("optimize-dir");
    std::fs::write(dir.path("in.png"), bloated_png()).unwrap();
    let output = rupa_image(&[
        "optimize",
        &dir.path("in.png"),
        "-d",
        &dir.path("out"),
        "--keep-metadata",
        "-e",
        "fast",
    ]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let optimized = std::fs::read(dir.path("out/in.png")).unwrap();
    assert!(optimized.windows(4).any(|w| w == b"tEXt"));
    assert_eq!(std::fs::read(dir.path("in.png")).unwrap(), bloated_png(), "input untouched");

    // Optimizing a format without an optimizer is an error, not a silent copy.
    std::fs::write(dir.path("x.ppm"), PPM).unwrap();
    let output = rupa_image(&["optimize", &dir.path("x.ppm"), "--in-place"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("not supported yet"));
}

/// A 64×64 RGB image with grain: thousands of colors no filter predicts.
fn grainy_ppm() -> Vec<u8> {
    let mut out = b"P6\n64 64\n255\n".to_vec();
    let mut seed = 7_u32;
    for y in 0..64_u8 {
        for x in 0..64_u8 {
            for base in [x * 3, y * 3, x.wrapping_add(y)] {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                out.push(base.wrapping_add(u8::try_from(seed >> 28).unwrap()));
            }
        }
    }
    out
}

#[test]
fn lossy_mode_uses_a_palette_and_validates_quality() {
    let dir = TempDir::new("lossy");
    std::fs::write(dir.path("grain.ppm"), grainy_ppm()).unwrap();
    let output = rupa_image(&["convert", &dir.path("grain.ppm"), "-o", &dir.path("exact.png")]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let exact = std::fs::read(dir.path("exact.png")).unwrap();

    let output =
        rupa_image(&["optimize", &dir.path("exact.png"), "-o", &dir.path("small.png"), "-q", "60"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let small = std::fs::read(dir.path("small.png")).unwrap();
    assert!(small.len() < exact.len(), "{} < {}", small.len(), exact.len());
    assert!(small.windows(4).any(|w| w == b"PLTE"), "stored as a palette");

    // Converting straight to a lossy PNG works too; other targets refuse it.
    let output =
        rupa_image(&["convert", &dir.path("grain.ppm"), "-o", &dir.path("direct.png"), "--lossy"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    for bad in [
        vec!["optimize", "x.png", "-d", "out", "-q", "101"],
        vec!["optimize", "x.png", "-d", "out", "--quality", "high"],
        vec!["convert", "x.ppm", "--to", "bmp", "--lossy"],
    ] {
        let output = rupa_image(&bad);
        assert!(!output.status.success(), "{bad:?}");
    }
}

#[test]
fn writes_recompresses_and_reads_jpeg() {
    let dir = TempDir::new("jpeg");
    std::fs::write(dir.path("grain.ppm"), grainy_ppm()).unwrap();
    let output =
        rupa_image(&["convert", &dir.path("grain.ppm"), "-o", &dir.path("photo.jpg"), "-q", "95"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let jpeg = std::fs::read(dir.path("photo.jpg")).unwrap();
    assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));

    // Without lossy mode the pixels stay; ours are optimized already.
    let output = rupa_image(&["optimize", &dir.path("photo.jpg"), "-d", &dir.path("same")]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(std::fs::read(dir.path("same/photo.jpg")).unwrap().len() <= jpeg.len());
    let output =
        rupa_image(&["optimize", &dir.path("photo.jpg"), "-d", &dir.path("out"), "-q", "60"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains("64x64"), "size in the report");
    let smaller = std::fs::read(dir.path("out/photo.jpg")).unwrap();
    assert!(smaller.len() < jpeg.len(), "{} < {}", smaller.len(), jpeg.len());

    let output = rupa_image(&["convert", &dir.path("out/photo.jpg"), "--to", "png"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(std::fs::read(dir.path("out/photo.png")).unwrap().starts_with(b"\x89PNG"));
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Names of the files in a directory, sorted.
fn names(dir: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap();
    let mut names: Vec<String> =
        entries.map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn keeps_every_part_of_a_name_with_dots() {
    let dir = TempDir::new("dots");
    std::fs::write(dir.path("a.1.ppm"), PPM).unwrap();
    std::fs::write(dir.path("a.2.ppm"), PPM).unwrap();
    let output =
        rupa_image(&["convert", &dir.path("a.1.ppm"), &dir.path("a.2.ppm"), "--to", "qoi"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(names(&dir.0), ["a.1.ppm", "a.1.qoi", "a.2.ppm", "a.2.qoi"]);
}

#[test]
fn refuses_inputs_that_share_an_output() {
    let dir = TempDir::new("clash");
    for name in ["a.ppm", "a.pnm", "b.ppm"] {
        std::fs::write(dir.path(name), PPM).unwrap();
    }
    std::fs::write(dir.path("a.qoi"), b"keep me").unwrap();
    let inputs = [dir.path("a.ppm"), dir.path("a.pnm"), dir.path("b.ppm")];
    let output =
        rupa_image(&["convert", &inputs[0], &inputs[1], &inputs[2], "--to", "qoi", "--force"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stderr(&output).matches("would also be written from").count(), 2);
    assert_eq!(std::fs::read(dir.path("a.qoi")).unwrap(), b"keep me", "neither was written");
    assert!(std::fs::read(dir.path("b.qoi")).unwrap().starts_with(b"qoif"), "b is unaffected");

    // The same name from two directories, before the output directory exists.
    std::fs::create_dir(dir.path("sub")).unwrap();
    let other = if cfg!(any(windows, target_os = "macos")) { "sub/B.ppm" } else { "sub/b.ppm" };
    std::fs::write(dir.path(other), PPM).unwrap();
    let output = rupa_image(&[
        "convert",
        &dir.path("b.ppm"),
        &dir.path(other),
        "--to",
        "qoi",
        "-d",
        &dir.path("new"),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stderr(&output).matches("would also be written from").count(), 2);
    assert!(!std::path::Path::new(&dir.path("new")).exists());
}

#[test]
fn never_overwrites_another_input() {
    let dir = TempDir::new("input-clash");
    std::fs::write(dir.path("a.ppm"), PPM).unwrap();
    assert!(rupa_image(&["convert", &dir.path("a.ppm"), "--to", "png"]).status.success());
    let png = std::fs::read(dir.path("a.png")).unwrap();
    let output =
        rupa_image(&["convert", &dir.path("a.ppm"), &dir.path("a.png"), "--to", "png", "--force"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("would"), "{}", stderr(&output));
    assert_eq!(std::fs::read(dir.path("a.png")).unwrap(), png);
}

#[test]
fn reports_the_size_of_every_optimized_format() {
    let dir = TempDir::new("sizes");
    std::fs::write(dir.path("grain.ppm"), grainy_ppm()).unwrap();
    for (name, quality) in
        [("a.png", None), ("b.jpg", None), ("c.webp", None), ("d.webp", Some("70"))]
    {
        let (source, path) = (dir.path("grain.ppm"), dir.path(name));
        let mut args = vec!["convert", &source, "-o", &path];
        args.extend(quality.iter().flat_map(|q| ["-q", q]));
        assert!(rupa_image(&args).status.success(), "{name}");
        let output = rupa_image(&["optimize", &path, "--in-place", "--json"]);
        let text = stdout(&output);
        assert!(text.contains("\"width\":64,\"height\":64"), "{name}: {text}");
    }
}

#[test]
fn a_wrong_source_format_is_an_error() {
    let dir = TempDir::new("mislabeled");
    std::fs::write(dir.path("a.ppm"), PPM).unwrap();
    let real = dir.path("really-png.webp");
    let made = rupa_image(&["convert", &dir.path("a.ppm"), "--to", "png", "-o", &real]);
    assert!(made.status.success(), "{}", stderr(&made));
    let to = dir.path("out.webp");
    let output = rupa_image(&["convert", &real, "--from", "webp", "--to", "webp", "-o", &to]);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    assert!(!std::path::Path::new(&to).exists());
    // Detection gets it right.
    assert!(rupa_image(&["convert", &real, "-o", &to]).status.success());
    assert!(std::fs::read(&to).unwrap().starts_with(b"RIFF"));
}

#[test]
fn explains_directories_and_files_that_are_no_images() {
    let dir = TempDir::new("messages");
    let folder = dir.0.to_str().unwrap();
    for args in [vec!["info", folder], vec!["optimize", folder, "--in-place"]] {
        let output = rupa_image(&args);
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("is a directory"), "{}", stderr(&output));
    }

    std::fs::write(dir.path("empty.png"), b"").unwrap();
    std::fs::write(dir.path("text.png"), b"hello").unwrap();
    std::fs::write(dir.path("a.ppm"), PPM).unwrap();
    assert!(rupa_image(&["convert", &dir.path("a.ppm"), "--to", "tga"]).status.success());
    let output =
        rupa_image(&["info", &dir.path("empty.png"), &dir.path("text.png"), &dir.path("a.tga")]);
    let text = stdout(&output);
    assert_eq!(text.matches("unknown format").count(), 2, "{text}");
    assert!(text.contains(": TGA, "), "{text}");

    let output = rupa_image(&["optimize", &dir.path("a.ppm"), "--in-place"]);
    assert!(stderr(&output).contains("PNG, JPEG and WebP are"), "{}", stderr(&output));
    let output = rupa_image(&["optimize", &dir.path("empty.png"), "--in-place"]);
    assert!(stderr(&output).contains("the file is empty"), "{}", stderr(&output));
}

#[test]
fn max_pixels_limits_the_input() {
    let dir = TempDir::new("max-pixels");
    std::fs::write(dir.path("a.ppm"), PPM).unwrap();
    let run = |n: &str| {
        let to = dir.path("a.qoi");
        rupa_image(&["convert", &dir.path("a.ppm"), "-o", &to, "--force", "--max-pixels", n])
    };
    assert_eq!(run("1").status.code(), Some(1));
    assert!(run("2").status.success());
    assert_eq!(run("none").status.code(), Some(2));
}

#[test]
fn refuses_to_replace_a_read_only_file() {
    let dir = TempDir::new("read-only");
    std::fs::write(dir.path("a.png"), bloated_png()).unwrap();
    let mut permissions = std::fs::metadata(dir.path("a.png")).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(dir.path("a.png"), permissions.clone()).unwrap();
    let output = rupa_image(&["optimize", &dir.path("a.png"), "--in-place"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("read-only"), "{}", stderr(&output));
    assert_eq!(std::fs::read(dir.path("a.png")).unwrap(), bloated_png());
    assert_eq!(names(&dir.0), ["a.png"], "no temporary file is left");
    #[allow(clippy::permissions_set_readonly_false, reason = "so that Windows can delete it")]
    permissions.set_readonly(false);
    std::fs::set_permissions(dir.path("a.png"), permissions).unwrap();
}

#[cfg(unix)]
#[test]
fn in_place_keeps_links_and_permissions() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    let dir = TempDir::new("links");
    std::fs::create_dir(dir.path("real")).unwrap();
    std::fs::write(dir.path("real/a.png"), bloated_png()).unwrap();
    let private = std::fs::Permissions::from_mode(0o640);
    std::fs::set_permissions(dir.path("real/a.png"), private).unwrap();
    symlink("real/a.png", dir.path("link.png")).unwrap();

    let output = rupa_image(&["optimize", &dir.path("link.png"), "--in-place"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(std::fs::symlink_metadata(dir.path("link.png")).unwrap().is_symlink());
    let target = std::fs::metadata(dir.path("real/a.png")).unwrap();
    assert!(target.len() < u64::try_from(bloated_png().len()).unwrap());
    assert_eq!(target.permissions().mode() & 0o777, 0o640);
    assert_eq!(names(&dir.0.join("real")), ["a.png"]);

    // A file and a link to it are one output.
    let output =
        rupa_image(&["optimize", &dir.path("link.png"), &dir.path("real/a.png"), "--in-place"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("would also be written from"), "{}", stderr(&output));

    // A link that points nowhere is never replaced.
    symlink("missing.qoi", dir.path("broken.qoi")).unwrap();
    std::fs::write(dir.path("a.ppm"), PPM).unwrap();
    let (from, to) = (dir.path("a.ppm"), dir.path("broken.qoi"));
    for extra in [None, Some("--force")] {
        let mut args = vec!["convert", &from, "-o", &to];
        args.extend(extra);
        assert_eq!(rupa_image(&args).status.code(), Some(1));
    }
    assert!(std::fs::symlink_metadata(&to).unwrap().is_symlink());
}
