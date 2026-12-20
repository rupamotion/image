//! The `convert` and `optimize` commands: read files, transform them, write results.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rupamotion_image::{
    Effort, EncodeOptions, Format, Image, Limits, OptimizeOptions, can_decode, can_optimize,
    decode_as, default_quality, detect_format, encode_with, optimize,
};

use crate::output::{format_change, format_size, json_string};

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

/// Processes every input, reporting each result. Exit code 1 if any failed.
pub(crate) fn run(job: &Job, out: &mut impl Write) -> io::Result<ExitCode> {
    let mut failed = false;
    if job.json {
        out.write_all(b"[")?;
    }
    for (index, input) in job.inputs.iter().enumerate() {
        let output = job.output.clone().unwrap_or_else(|| default_output(input, job));
        let result = process_file(input, &output, job);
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

/// Converting: `<dir>/<stem>.<target extension>`. Optimizing: the same name,
/// in the output directory, or the input itself in place.
fn default_output(input: &Path, job: &Job) -> PathBuf {
    let name = match job.action {
        Action::Convert(to) => {
            let extension = to.extensions().first().copied().unwrap_or("out");
            Path::new(input.file_stem().unwrap_or_default()).with_extension(extension)
        }
        Action::Optimize => PathBuf::from(input.file_name().unwrap_or_default()),
    };
    match &job.out_dir {
        Some(dir) => dir.join(name),
        None => input.with_file_name(name),
    }
}

/// Width and height from a PNG or JPEG header, for reports on optimized files.
fn encoded_size(bytes: &[u8]) -> (u32, u32) {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return jpeg_size(bytes).unwrap_or((0, 0));
    }
    let field = |at: usize| {
        bytes
            .get(at..at.saturating_add(4))
            .and_then(|b| b.try_into().ok())
            .map_or(0, u32::from_be_bytes)
    };
    (field(16), field(20))
}

/// Width and height from a JPEG's start-of-frame segment.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2_usize;
    loop {
        let marker = bytes.get(at.checked_add(1)?).copied()?;
        let length = usize::from(u16::from_be_bytes(
            bytes.get(at.checked_add(2)?..at.checked_add(4)?)?.try_into().ok()?,
        ));
        // SOF0 to SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let field = |offset: usize| -> Option<u32> {
                let start = at.checked_add(offset)?;
                let pair: [u8; 2] = bytes.get(start..start.checked_add(2)?)?.try_into().ok()?;
                Some(u32::from(u16::from_be_bytes(pair)))
            };
            return Some((field(7)?, field(5)?));
        }
        at = at.checked_add(2)?.checked_add(length)?;
    }
}

fn process_file(input: &Path, output: &Path, job: &Job) -> Result<Done, String> {
    let bytes = fs::read(input).map_err(|e| e.to_string())?;
    let limits = Limits::default();
    let from = job
        .from
        .or_else(|| detect_format(&bytes))
        .or_else(|| format_of_path(input))
        .ok_or("unknown image format; use --from to name it")?;
    let to = match job.action {
        Action::Convert(to) => to,
        Action::Optimize => from,
    };

    let (encoded, width, height) = if from == to && can_optimize(from) {
        let mut options = OptimizeOptions::default();
        options.effort = job.effort;
        options.keep_metadata = job.keep_metadata;
        // Converting JPEG to JPEG encodes it again, at the default quality if
        // none is given; optimizing it needs lossy mode, asked for explicitly.
        options.quality = match job.action {
            Action::Convert(_) => job.quality.or(default_quality(from)),
            Action::Optimize => job.quality,
        };
        if options.quality.is_none() && from == Format::Jpeg {
            return Err(String::from(
                "optimizing JPEG without changing pixels is not supported yet; use --lossy or --quality",
            ));
        }
        let encoded = optimize(&bytes, &options, &limits).map_err(|e| e.to_string())?;
        let (width, height) = encoded_size(&encoded);
        (encoded, width, height)
    } else if job.action == Action::Optimize {
        return Err(format!("optimizing {} is not supported yet; PNG and JPEG are", from.name()));
    } else {
        if !can_decode(from) {
            return Err(format!("reading {} is not supported yet", from.name()));
        }
        let image: Image = decode_as(&bytes, from, &limits).map_err(|e| e.to_string())?;
        let mut options = EncodeOptions::default();
        options.effort = job.effort;
        options.quality = job.quality;
        let encoded = encode_with(&image, to, &options).map_err(|e| e.to_string())?;
        (encoded, image.width(), image.height())
    };

    let same_file = output.exists()
        && fs::canonicalize(input).is_ok_and(|i| fs::canonicalize(output).is_ok_and(|o| o == i));
    if output.exists() {
        if same_file && !job.in_place {
            return Err(String::from(
                "output would overwrite the input; use --in-place to replace it",
            ));
        }
        if !same_file && !job.force {
            return Err(format!(
                "{} exists; use --force to overwrite it",
                output.to_string_lossy()
            ));
        }
    }
    let unchanged = same_file && encoded == bytes;
    if !unchanged {
        write_atomically(output, &encoded)
            .map_err(|e| format!("cannot write {}: {e}", output.to_string_lossy()))?;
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

/// Writes to a temporary file next to `path`, then renames it into place, so a
/// failure never leaves a half-written image behind.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
