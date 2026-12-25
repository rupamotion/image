//! The `convert` and `optimize` commands: read files, transform them, write results.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rupamotion_image::{
    ConvertOptions, Effort, Format, Limits, OptimizeOptions, can_decode, can_optimize,
    convert_with, detect_format, dimensions, optimize,
};

use crate::output::{format_change, format_size, json_string};
use crate::plan::plan;
use crate::write::write_atomically;

/// What to do with each input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Re-encode in another format. Same format: optimize where supported.
    Convert(Format),
    /// Make files smaller without changing pixels.
    Optimize,
}

/// What to process and where to write it.
#[derive(Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent command-line flags")]
pub(crate) struct Job {
    pub(crate) action: Action,
    pub(crate) inputs: Vec<PathBuf>,
    /// Exact output path; only with a single input.
    pub(crate) output: Option<PathBuf>,
    /// Directory for outputs named after their inputs.
    pub(crate) out_dir: Option<PathBuf>,
    /// Replace each input (optimize only).
    pub(crate) in_place: bool,
    pub(crate) from: Option<Format>,
    pub(crate) effort: Effort,
    pub(crate) keep_metadata: bool,
    /// Lossy mode at this quality; `None` keeps every pixel.
    pub(crate) quality: Option<u8>,
    /// Largest accepted width × height; `None` for the default.
    pub(crate) max_pixels: Option<u64>,
    pub(crate) force: bool,
    pub(crate) json: bool,
}

struct Done {
    output: PathBuf,
    from: Format,
    to: Format,
    width: u32,
    height: u32,
    in_bytes: u64,
    out_bytes: u64,
    /// Nothing was written because the output would equal the input.
    unchanged: bool,
}

/// The format a file extension names, if any.
pub(crate) fn format_of_path(path: &Path) -> Option<Format> {
    path.extension().and_then(|e| e.to_str()).and_then(Format::from_extension)
}

/// The format of the file at `path`, given its first bytes. The extension
/// counts only for TGA, which has no signature: any other file that does not
/// start like an image is not one.
pub(crate) fn format_of_file(path: &Path, bytes: &[u8]) -> Option<Format> {
    detect_format(bytes).or_else(|| {
        format_of_path(path).filter(|&f| f == Format::Tga && dimensions(bytes, f).is_some())
    })
}

/// Processes every input, reporting each result. Exit code 1 if any failed.
pub(crate) fn run(job: &Job, out: &mut impl Write) -> io::Result<ExitCode> {
    let mut failed = false;
    if job.json {
        out.write_all(b"[")?;
    }
    let mut written = HashSet::new();
    for (index, (input, output)) in job.inputs.iter().zip(plan(job)).enumerate() {
        let result = output.and_then(|output| process_file(input, &output, job, &mut written));
        failed |= result.is_err();
        let shown = input.to_string_lossy();
        if job.json {
            let separator = if index == 0 { "" } else { "," };
            write!(out, "{separator}{{\"input\":{},{}}}", json_string(&shown), json_body(&result))?;
        } else {
            match &result {
                Ok(done) => {
                    let sizes = if done.unchanged {
                        format!("{} (already optimal)", format_size(done.in_bytes))
                    } else {
                        format!(
                            "{} -> {} ({})",
                            format_size(done.in_bytes),
                            format_size(done.out_bytes),
                            format_change(done.in_bytes, done.out_bytes)
                        )
                    };
                    let target = done.output.to_string_lossy();
                    writeln!(out, "{shown} -> {target}  {}x{}  {sizes}", done.width, done.height)?;
                }
                Err(error) => {
                    let _ = writeln!(io::stderr(), "rupa-image: {shown}: {error}");
                }
            }
        }
    }
    if job.json {
        out.write_all(b"]\n")?;
    }
    Ok(if failed { ExitCode::from(crate::EXIT_FAILURE) } else { ExitCode::SUCCESS })
}

fn json_body(result: &Result<Done, String>) -> String {
    match result {
        Ok(done) => format!(
            "\"output\":{},\"from\":{},\"to\":{},\"width\":{},\"height\":{},\"inputBytes\":{},\"outputBytes\":{},\"unchanged\":{}",
            json_string(&done.output.to_string_lossy()),
            json_string(done.from.id()),
            json_string(done.to.id()),
            done.width,
            done.height,
            done.in_bytes,
            done.out_bytes,
            done.unchanged,
        ),
        Err(error) => format!("\"error\":{}", json_string(error)),
    }
}

fn limits(job: &Job) -> Limits {
    let mut limits = Limits::default();
    if let Some(max_pixels) = job.max_pixels {
        limits.max_pixels = max_pixels;
        // Room for the largest pixels, 16-bit RGBA, so that a raised limit
        // is not stopped by the one on memory.
        limits.max_alloc_bytes = limits.max_alloc_bytes.max(max_pixels.saturating_mul(8));
    }
    limits
}

/// The bytes of `job`'s result for one input, with its source and target format.
fn transform(input: &Path, bytes: &[u8], job: &Job) -> Result<(Vec<u8>, Format, Format), String> {
    if bytes.is_empty() {
        return Err(String::from("the file is empty"));
    }
    let from = job.from.or_else(|| format_of_file(input, bytes)).ok_or(match job.action {
        Action::Convert(_) => "unknown image format; use --from to name it",
        Action::Optimize => "unknown image format",
    })?;
    let limits = limits(job);
    let (result, to) = match job.action {
        Action::Optimize => {
            if !can_optimize(from) {
                return Err(format!(
                    "optimizing {} is not supported yet; PNG, JPEG and WebP are",
                    from.name()
                ));
            }
            let mut options = OptimizeOptions::default()
                .with_effort(job.effort)
                .with_keep_metadata(job.keep_metadata);
            options.quality = job.quality;
            (optimize(bytes, &options, &limits), from)
        }
        Action::Convert(to) => {
            if !can_decode(from) {
                return Err(format!("reading {} is not supported yet", from.name()));
            }
            let mut options = ConvertOptions::default().with_from(from).with_effort(job.effort);
            options.quality = job.quality;
            (convert_with(bytes, to, &options, &limits), to)
        }
    };
    Ok((result.map_err(|e| e.to_string())?, from, to))
}

/// `written` holds the files written so far, by their real paths.
fn process_file(
    input: &Path,
    output: &Path,
    job: &Job,
    written: &mut HashSet<PathBuf>,
) -> Result<Done, String> {
    let bytes = fs::read(input).map_err(|e| e.to_string())?;
    let (encoded, from, to) = transform(input, &bytes, job)?;
    let (width, height) =
        dimensions(&encoded, to).ok_or("internal error: the result has no size")?;

    let unchanged = job.in_place && encoded == bytes;
    if !unchanged {
        let shown = output.to_string_lossy();
        if let Ok(real) = fs::canonicalize(output) {
            // The plan found no clash, but some file systems treat more names
            // as equal than it does. And the file may be new since the plan.
            if written.contains(&real) {
                return Err(format!("{shown} was just written from another input"));
            }
            if !job.in_place && !job.force {
                return Err(format!("{shown} exists; use --force to overwrite it"));
            }
        }
        write_atomically(output, &encoded).map_err(|e| format!("cannot write {shown}: {e}"))?;
        written.extend(fs::canonicalize(output));
    }

    Ok(Done {
        output: output.to_path_buf(),
        from,
        to,
        width,
        height,
        in_bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        out_bytes: u64::try_from(encoded.len()).unwrap_or(u64::MAX),
        unchanged,
    })
}
