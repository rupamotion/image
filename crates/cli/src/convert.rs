//! The `convert` command.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rupamotion_image::{Format, Limits, can_decode, decode_as, detect_format, encode};

use crate::output::{format_change, format_size, json_string};

/// What to convert and where.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub(crate) inputs: Vec<PathBuf>,
    /// Exact output path; only with a single input.
    pub(crate) output: Option<PathBuf>,
    /// Directory for outputs named after their inputs.
    pub(crate) out_dir: Option<PathBuf>,
    pub(crate) from: Option<Format>,
    pub(crate) to: Format,
    pub(crate) force: bool,
    pub(crate) json: bool,
}

struct Done {
    output: PathBuf,
    from: Format,
    width: u32,
    height: u32,
    in_bytes: u64,
    out_bytes: u64,
}

/// The format a file extension names, if any.
pub(crate) fn format_of_path(path: &Path) -> Option<Format> {
    path.extension().and_then(|e| e.to_str()).and_then(Format::from_extension)
}

/// Converts every input, reporting each result. Exit code 1 if any failed.
pub(crate) fn run(job: &Job, out: &mut impl Write) -> io::Result<ExitCode> {
    let mut failed = false;
    if job.json {
        out.write_all(b"[")?;
    }
    for (index, input) in job.inputs.iter().enumerate() {
        let output = job.output.clone().unwrap_or_else(|| default_output(input, job));
        let result = convert_file(input, &output, job);
        failed |= result.is_err();
        let shown = input.to_string_lossy();
        if job.json {
            let separator = if index == 0 { "" } else { "," };
            let body = match &result {
                Ok(done) => format!(
                    "\"output\":{},\"from\":{},\"to\":{},\"width\":{},\"height\":{},\"inputBytes\":{},\"outputBytes\":{}",
                    json_string(&done.output.to_string_lossy()),
                    json_string(done.from.id()),
                    json_string(job.to.id()),
                    done.width,
                    done.height,
                    done.in_bytes,
                    done.out_bytes,
                ),
                Err(error) => format!("\"error\":{}", json_string(error)),
            };
            write!(out, "{separator}{{\"input\":{},{body}}}", json_string(&shown))?;
        } else {
            match &result {
                Ok(done) => writeln!(
                    out,
                    "{shown} -> {}  {}x{}  {} -> {} ({})",
                    done.output.to_string_lossy(),
                    done.width,
                    done.height,
                    format_size(done.in_bytes),
                    format_size(done.out_bytes),
                    format_change(done.in_bytes, done.out_bytes),
                )?,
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

/// `<out_dir or input dir>/<input stem>.<target extension>`.
fn default_output(input: &Path, job: &Job) -> PathBuf {
    let extension = job.to.extensions().first().copied().unwrap_or("out");
    let name = Path::new(input.file_stem().unwrap_or_default()).with_extension(extension);
    match &job.out_dir {
        Some(dir) => dir.join(name),
        None => input.with_file_name(name),
    }
}

fn convert_file(input: &Path, output: &Path, job: &Job) -> Result<Done, String> {
    let bytes = fs::read(input).map_err(|e| e.to_string())?;
    let from = job
        .from
        .or_else(|| detect_format(&bytes))
        .or_else(|| format_of_path(input))
        .ok_or("unknown image format; use --from to name it")?;
    if !can_decode(from) {
        return Err(format!("reading {} is not supported yet", from.name()));
    }
    let image = decode_as(&bytes, from, &Limits::default()).map_err(|e| e.to_string())?;
    let encoded = encode(&image, job.to).map_err(|e| e.to_string())?;

    if output.exists() {
        let same =
            fs::canonicalize(input).is_ok_and(|i| fs::canonicalize(output).is_ok_and(|o| o == i));
        if same {
            return Err(String::from("output would overwrite the input"));
        }
        if !job.force {
            return Err(format!(
                "{} exists; use --force to overwrite it",
                output.to_string_lossy()
            ));
        }
    }
    write_atomically(output, &encoded)
        .map_err(|e| format!("cannot write {}: {e}", output.to_string_lossy()))?;

    Ok(Done {
        output: output.to_path_buf(),
        from,
        width: image.width(),
        height: image.height(),
        in_bytes: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        out_bytes: u64::try_from(encoded.len()).unwrap_or(u64::MAX),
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
