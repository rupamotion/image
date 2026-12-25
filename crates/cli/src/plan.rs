//! Works out where every result goes before any file is read, so that mistakes
//! are reported before time is spent encoding, and no result replaces another.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use crate::convert::{Action, Job};
use crate::write::check_replaceable;

/// The output path of each input, or why it cannot be processed.
pub(crate) fn plan(job: &Job) -> Vec<Result<PathBuf, String>> {
    let outputs: Vec<PathBuf> = job
        .inputs
        .iter()
        .map(|input| job.output.clone().unwrap_or_else(|| default_output(input, job)))
        .collect();
    let input_keys: Vec<OsString> = job.inputs.iter().map(|input| key(input)).collect();
    let output_keys: Vec<OsString> = outputs.iter().map(|output| key(output)).collect();
    let mut writers: HashMap<&OsString, Vec<usize>> = HashMap::new();
    for (index, output) in output_keys.iter().enumerate() {
        writers.entry(output).or_default().push(index);
    }

    let mut plans = Vec::with_capacity(outputs.len());
    let keys = input_keys.iter().zip(&output_keys);
    for (index, ((input, output), (input_key, output_key))) in
        job.inputs.iter().zip(&outputs).zip(keys).enumerate()
    {
        // Another input with this output, or one this output would replace.
        let clash = writers.get(output_key).and_then(|all| all.iter().find(|&&i| i != index));
        let replaced = input_keys.iter().position(|other| other == output_key);
        let other = |at: usize| job.inputs.get(at).map(|path| path.to_string_lossy());
        let shown = output.to_string_lossy();
        plans.push(if input.is_dir() {
            Err(String::from("is a directory; name the image files in it instead"))
        } else if let Some(other) = clash.copied().and_then(other) {
            Err(format!("{shown} would also be written from {other}; convert them separately"))
        } else if input_key == output_key {
            if job.in_place {
                check_replaceable(output).map(|()| output.clone())
            } else {
                Err(String::from("output would overwrite the input; use --in-place to replace it"))
            }
        } else if let Some(other) = replaced.and_then(other) {
            Err(format!("{shown} would overwrite {other}, which is also an input"))
        } else {
            check_new(output, job).map(|()| output.clone())
        });
    }
    plans
}

/// Whether `output`, which is not an input, may be written.
fn check_new(output: &Path, job: &Job) -> Result<(), String> {
    // Unlike `exists`, this also sees a symbolic link that points nowhere.
    if fs::symlink_metadata(output).is_err() {
        return Ok(());
    }
    let shown = output.to_string_lossy();
    if output.is_dir() {
        return Err(format!("{shown} is a directory; use --out-dir to write into it"));
    }
    if !job.force {
        return Err(format!("{shown} exists; use --force to overwrite it"));
    }
    check_replaceable(output)
}

/// Converting: `<dir>/<name without extension>.<target extension>`.
/// Optimizing: the same name, in the output directory, or the input itself in place.
fn default_output(input: &Path, job: &Job) -> PathBuf {
    let name = match job.action {
        Action::Convert(to) => {
            // Not `Path::with_extension`: it would cut "a.1" to "a".
            let mut name = input.file_stem().unwrap_or_default().to_os_string();
            name.push(".");
            name.push(to.extensions().first().copied().unwrap_or("out"));
            name
        }
        Action::Optimize => input.file_name().unwrap_or_default().to_os_string(),
    };
    match &job.out_dir {
        Some(dir) => dir.join(name),
        None => input.with_file_name(name),
    }
}

/// A form of `path` that is equal for paths to the same file, whether or not
/// it exists yet: links resolved, and case ignored where file systems usually do.
fn key(path: &Path) -> OsString {
    let resolved = resolve(path);
    if cfg!(any(windows, target_os = "macos")) {
        resolved.to_string_lossy().to_lowercase().into()
    } else {
        resolved.into_os_string()
    }
}

/// `path` with its longest existing part canonicalized.
fn resolve(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    for ancestor in absolute.ancestors() {
        if let Ok(existing) = fs::canonicalize(ancestor) {
            return match absolute.strip_prefix(ancestor) {
                Ok(rest) if rest.as_os_str().is_empty() => existing,
                Ok(rest) => existing.join(rest),
                Err(_) => break,
            };
        }
    }
    absolute
}
