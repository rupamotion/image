//! `rupa-image`: command-line image compressor and converter.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rupamotion_image::{Format, VERSION, detect_format};

const HELP: &str = "\
rupa-image: tiny, fast, private image compression and conversion

Usage:
  rupa-image <command> [options]

Commands:
  info <file>...   Show the format and size of image files
  formats          List known image formats

Options:
  --json           Print JSON instead of text
  -h, --help       Print help
  -V, --version    Print version

Everything runs on your machine. No image data leaves it.
";

/// Bytes read from each file for format detection. AVIF/HEIF brand lists can be long.
const SNIFF_LEN: u64 = 4096;

const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Formats { json: bool },
    Info { files: Vec<PathBuf>, json: bool },
}

fn main() -> ExitCode {
    let command = match parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            let _ = writeln!(
                io::stderr(),
                "rupa-image: {error}\n\nRun 'rupa-image --help' for usage."
            );
            return ExitCode::from(EXIT_USAGE);
        }
    };

    let mut stdout = BufWriter::new(io::stdout().lock());
    let result = run(&command, &mut stdout).and_then(|code| stdout.flush().map(|()| code));
    match result {
        Ok(code) => code,
        // The reader went away, as in `rupa-image formats | head -1`. Not an error.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "rupa-image: {error}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut parser = lexopt::Parser::from_args(args);
    let mut command: Option<String> = None;
    let mut operands = Vec::new();
    let mut json = false;

    while let Some(arg) = parser.next()? {
        match arg {
            Short('h') | Long("help") => return Ok(Command::Help),
            Short('V') | Long("version") => return Ok(Command::Version),
            Long("json") => json = true,
            Value(value) if command.is_none() => command = Some(value.string()?),
            Value(value) => operands.push(PathBuf::from(value)),
            _ => return Err(arg.unexpected()),
        }
    }

    match command.as_deref() {
        None => Ok(Command::Help),
        Some("info") if operands.is_empty() => Err("'info' needs at least one file".into()),
        Some("info") => Ok(Command::Info {
            files: operands,
            json,
        }),
        Some("formats") if !operands.is_empty() => Err("'formats' takes no arguments".into()),
        Some("formats") => Ok(Command::Formats { json }),
        Some(other) => Err(format!("unknown command '{other}'").into()),
    }
}

fn run(command: &Command, out: &mut impl Write) -> io::Result<ExitCode> {
    match command {
        Command::Help => out.write_all(HELP.as_bytes())?,
        Command::Version => writeln!(out, "rupa-image {VERSION}")?,
        Command::Formats { json } => write_formats(out, *json)?,
        Command::Info { files, json } => return write_info(out, files, *json),
    }
    Ok(ExitCode::SUCCESS)
}

fn write_formats(out: &mut impl Write, json: bool) -> io::Result<()> {
    if json {
        out.write_all(b"[")?;
        for (index, format) in Format::ALL.into_iter().enumerate() {
            let separator = if index == 0 { "" } else { "," };
            let extensions: Vec<String> =
                format.extensions().iter().map(|e| json_string(e)).collect();
            write!(
                out,
                "{separator}{{\"id\":{},\"name\":{},\"mime\":{},\"extensions\":[{}]}}",
                json_string(format.id()),
                json_string(format.name()),
                json_string(format.mime_type()),
                extensions.join(",")
            )?;
        }
        return out.write_all(b"]\n");
    }
    for format in Format::ALL {
        writeln!(
            out,
            "{:<6} {:<8} {:<24} {}",
            format.id(),
            format.name(),
            format.mime_type(),
            format.extensions().join(", ")
        )?;
    }
    Ok(())
}

struct FileInfo {
    format: Option<Format>,
    bytes: u64,
}

fn inspect(path: &Path) -> io::Result<FileInfo> {
    let file = File::open(path)?;
    let bytes = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(SNIFF_LEN).read_to_end(&mut head)?;
    Ok(FileInfo {
        format: detect_format(&head),
        bytes,
    })
}

fn write_info(out: &mut impl Write, files: &[PathBuf], json: bool) -> io::Result<ExitCode> {
    let mut failed = false;
    if json {
        out.write_all(b"[")?;
    }
    for (index, path) in files.iter().enumerate() {
        let shown = path.to_string_lossy();
        let result = inspect(path);
        failed |= result.is_err();
        if json {
            let separator = if index == 0 { "" } else { "," };
            let body = match &result {
                Ok(info) => format!(
                    "\"format\":{},\"mime\":{},\"bytes\":{}",
                    info.format
                        .map_or_else(|| "null".into(), |f| json_string(f.id())),
                    info.format
                        .map_or_else(|| "null".into(), |f| json_string(f.mime_type())),
                    info.bytes
                ),
                Err(error) => format!("\"error\":{}", json_string(&error.to_string())),
            };
            write!(
                out,
                "{separator}{{\"path\":{},{body}}}",
                json_string(&shown)
            )?;
        } else {
            match &result {
                Ok(info) => writeln!(
                    out,
                    "{shown}: {}, {}",
                    info.format.map_or("unknown format", Format::name),
                    format_size(info.bytes)
                )?,
                Err(error) => {
                    let _ = writeln!(io::stderr(), "rupa-image: {shown}: {error}");
                }
            }
        }
    }
    if json {
        out.write_all(b"]\n")?;
    }
    Ok(if failed {
        ExitCode::from(EXIT_FAILURE)
    } else {
        ExitCode::SUCCESS
    })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "sizes are shown rounded to one decimal"
)]
fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = UNITS[0];
    for next in &UNITS[1..] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

fn json_string(value: &str) -> String {
    use std::fmt::Write as _;

    let mut escaped = String::with_capacity(value.len().saturating_add(2));
    escaped.push('"');
    for c in value.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(escaped, "\\u{:04x}", u32::from(c));
            }
            c => escaped.push(c),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(test)]
mod tests {
    use super::{Command, format_size, json_string, parse};
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<std::ffi::OsString> {
        list.iter().map(Into::into).collect()
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse(args(&[])).unwrap(), Command::Help);
        assert_eq!(parse(args(&["-V"])).unwrap(), Command::Version);
        assert_eq!(
            parse(args(&["formats", "--json"])).unwrap(),
            Command::Formats { json: true }
        );
        assert_eq!(
            parse(args(&["info", "a.png", "b.jpg"])).unwrap(),
            Command::Info {
                files: vec![PathBuf::from("a.png"), PathBuf::from("b.jpg")],
                json: false
            }
        );
    }

    #[test]
    fn rejects_bad_usage() {
        assert!(parse(args(&["info"])).is_err());
        assert!(parse(args(&["formats", "extra"])).is_err());
        assert!(parse(args(&["explode"])).is_err());
        assert!(parse(args(&["info", "--nope", "a.png"])).is_err());
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_size(u64::MAX), "16.0 EiB");
    }

    #[test]
    fn escapes_json() {
        assert_eq!(json_string(r#"C:\a "b"	"#), r#""C:\\a \"b\"\t""#);
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
    }
}
