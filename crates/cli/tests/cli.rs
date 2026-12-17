//! End-to-end tests that run the real `rupa-image` binary.

#![allow(clippy::unwrap_used, reason = "test helpers should fail loudly")]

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
