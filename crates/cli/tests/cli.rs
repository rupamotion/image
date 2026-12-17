//! End-to-end tests that run the real `rupa-image` binary.

#![allow(clippy::unwrap_used, reason = "test helpers should fail loudly")]

use std::path::PathBuf;
use std::process::{Command, Output};

fn rupa_image(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rupa-image"))
        .args(args)
        .output()
        .unwrap()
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
    assert_eq!(
        stdout(&output),
        format!("rupa-image {}\n", env!("CARGO_PKG_VERSION"))
    );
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
    assert!(
        stdout(&output).ends_with(": PNG, 16 B\n"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn reports_missing_file_and_fails() {
    let output = rupa_image(&["info", "--json", "does-not-exist.png"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stdout(&output).contains("\"error\":"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn rejects_unknown_command_with_usage_code() {
    let output = rupa_image(&["explode"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown command"));
}
