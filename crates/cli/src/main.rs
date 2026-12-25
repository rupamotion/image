//! `rupa-image`: command-line image compressor and converter.

mod convert;
mod output;
mod plan;
mod write;

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rupamotion_image::{Effort, Format, VERSION, can_decode, can_encode, can_optimize};

use crate::convert::{Action, Job, format_of_file, format_of_path};
use crate::output::{format_size, json_string};

const HELP: &str = "\
rupa-image: tiny, fast, private image compression and conversion

Usage:
  rupa-image <command> [options]

Commands:
  optimize <file>... --in-place     Make PNG, JPEG and WebP files smaller without changing a pixel
  optimize <file>... --lossy -d <dir>  ...or much smaller: PNG with up to 256 colors,
                                    JPEG and WebP encoded again at a quality
  optimize <file>... -d <dir>       ...writing the results to another directory
  convert <file>... --to <format>   Convert files, writing <name>.<ext> next to each
  convert <file> -o <output>        Convert one file; the format follows the extension
  info <file>...                    Show the format and size of image files
  formats                           List formats and what can be read and written

Options for optimize and convert:
  -o, --output <file>    Output file (single input only)
  -d, --out-dir <dir>    Directory for outputs (created if missing)
  -e, --effort <level>   fast, default or max: how hard to search for a small file
      --lossy            Lossy mode at quality 80: PNG with up to 256 colors and
                         dithering, JPEG encoded again, lossy WebP
  -q, --quality <0-100>  Lossy mode at this quality (implies --lossy). PNGs that
                         cannot reach it stay lossless; for JPEG output it is
                         the usual JPEG quality (80 when not given), for WebP
                         about what cwebp gives at that number. WebP without
                         it is lossless
      --force            Overwrite existing output files
      --max-pixels <n>   Refuse images with more pixels than this
                         (268435456 when not given)
Optimize only:
      --in-place         Replace each input with its optimized version
      --keep-metadata    Keep text, time and Exif data, and video or gain maps after a
                         JPEG (color profile and orientation are always kept)
Convert only:
  -t, --to <format>      Output format, such as png, jpeg, webp, qoi, bmp, pnm or tga
  -f, --from <format>    Input format, when it cannot be detected (TGA)

Options:
  --json           Print JSON instead of text
  -h, --help       Print help
  -V, --version    Print version

Everything runs on your machine. No image data leaves it.
";

/// Bytes read from each file for format detection. AVIF/HEIF brand lists can be long.
const SNIFF_LEN: u64 = 4096;

pub(crate) const EXIT_FAILURE: u8 = 1;
const EXIT_USAGE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Version,
    Formats { json: bool },
    Info { files: Vec<PathBuf>, json: bool },
    Process(Job),
}

fn main() -> ExitCode {
    let command = match parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            let _ =
                writeln!(io::stderr(), "rupa-image: {error}\n\nRun 'rupa-image --help' for usage.");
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

fn parse_format(name: &str) -> Result<Format, lexopt::Error> {
    Format::from_id(name).or_else(|| Format::from_extension(name)).ok_or_else(|| {
        format!("unknown format '{name}'; run 'rupa-image formats' for the list").into()
    })
}

/// Quality for `--lossy` without `--quality`.
const DEFAULT_QUALITY: u8 = 80;

fn parse_quality(text: &str) -> Result<u8, lexopt::Error> {
    text.parse::<u8>()
        .ok()
        .filter(|&q| q <= 100)
        .ok_or_else(|| format!("quality must be a number from 0 to 100, not '{text}'").into())
}

fn parse_max_pixels(text: &str) -> Result<u64, lexopt::Error> {
    text.parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| format!("--max-pixels must be a whole number above 0, not '{text}'").into())
}

fn parse_effort(name: &str) -> Result<Effort, lexopt::Error> {
    Effort::from_name(name)
        .ok_or_else(|| format!("unknown effort '{name}'; use fast, default or max").into())
}

/// Options shared by `convert` and `optimize`.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "one field per command-line switch")]
struct Flags {
    output: Option<PathBuf>,
    out_dir: Option<PathBuf>,
    to: Option<Format>,
    from: Option<Format>,
    effort: Option<Effort>,
    in_place: bool,
    keep_metadata: bool,
    lossy: bool,
    quality: Option<u8>,
    max_pixels: Option<u64>,
    force: bool,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, lexopt::Error> {
    use lexopt::prelude::*;

    let mut parser = lexopt::Parser::from_args(args);
    let mut command: Option<String> = None;
    let mut operands = Vec::new();
    let mut json = false;
    let mut flags = Flags::default();
    let mut used_flag = None;

    while let Some(arg) = parser.next()? {
        match arg {
            Short('h') | Long("help") => return Ok(Command::Help),
            Short('V') | Long("version") => return Ok(Command::Version),
            Long("json") => json = true,
            Value(value) if command.is_none() => command = Some(value.string()?),
            Value(value) => operands.push(PathBuf::from(value)),
            _ => {
                used_flag = Some(format!("{arg:?}"));
                match arg {
                    Long("force") => flags.force = true,
                    Long("in-place") => flags.in_place = true,
                    Long("keep-metadata") => flags.keep_metadata = true,
                    Long("lossy") => flags.lossy = true,
                    Short('q') | Long("quality") => {
                        flags.quality = Some(parse_quality(&parser.value()?.string()?)?);
                    }
                    Long("max-pixels") => {
                        flags.max_pixels = Some(parse_max_pixels(&parser.value()?.string()?)?);
                    }
                    Short('o') | Long("output") => flags.output = Some(parser.value()?.into()),
                    Short('d') | Long("out-dir") => flags.out_dir = Some(parser.value()?.into()),
                    Short('t') | Long("to") => {
                        flags.to = Some(parse_format(&parser.value()?.string()?)?);
                    }
                    Short('f') | Long("from") => {
                        flags.from = Some(parse_format(&parser.value()?.string()?)?);
                    }
                    Short('e') | Long("effort") => {
                        flags.effort = Some(parse_effort(&parser.value()?.string()?)?);
                    }
                    _ => return Err(arg.unexpected()),
                }
            }
        }
    }

    match command.as_deref() {
        None => Ok(Command::Help),
        Some(name @ ("info" | "formats")) if used_flag.is_some() => {
            Err(format!("'{name}' only accepts --json").into())
        }
        Some("info") if operands.is_empty() => Err("'info' needs at least one file".into()),
        Some("info") => Ok(Command::Info { files: operands, json }),
        Some("formats") if !operands.is_empty() => Err("'formats' takes no arguments".into()),
        Some("formats") => Ok(Command::Formats { json }),
        Some("convert") => job(operands, flags, json, false),
        Some("optimize") => job(operands, flags, json, true),
        Some(other) => Err(format!("unknown command '{other}'").into()),
    }
}

/// Validates the flags of `convert` (`optimizing` false) or `optimize`.
fn job(
    inputs: Vec<PathBuf>,
    flags: Flags,
    json: bool,
    optimizing: bool,
) -> Result<Command, lexopt::Error> {
    let name = if optimizing { "optimize" } else { "convert" };
    if inputs.is_empty() {
        return Err(format!("'{name}' needs at least one file").into());
    }
    let targets = [flags.output.is_some(), flags.out_dir.is_some(), flags.in_place];
    if targets.iter().filter(|&&t| t).count() > 1 {
        return Err("use only one of -o, --out-dir and --in-place".into());
    }
    if flags.output.is_some() && inputs.len() > 1 {
        return Err("-o takes a single input; use --out-dir for several".into());
    }
    let action = if optimizing {
        if flags.to.is_some() || flags.from.is_some() {
            return Err("--to and --from only apply to 'convert'".into());
        }
        if !targets.contains(&true) {
            return Err("'optimize' needs --in-place, --out-dir <dir> or -o <file>".into());
        }
        Action::Optimize
    } else {
        if flags.in_place || flags.keep_metadata {
            return Err("--in-place and --keep-metadata only apply to 'optimize'".into());
        }
        let to = flags
            .to
            .or_else(|| flags.output.as_deref().and_then(format_of_path))
            .ok_or("'convert' needs --to <format>, or -o with a known file extension")?;
        if !can_encode(to) {
            return Err(format!("writing {} is not supported yet", to.name()).into());
        }
        if (flags.lossy || flags.quality.is_some())
            && !matches!(to, Format::Png | Format::Jpeg | Format::WebP)
        {
            return Err("--lossy and --quality apply to PNG, JPEG and WebP output".into());
        }
        Action::Convert(to)
    };
    let quality = flags.quality.or(flags.lossy.then_some(DEFAULT_QUALITY));
    Ok(Command::Process(Job {
        action,
        inputs,
        output: flags.output,
        out_dir: flags.out_dir,
        in_place: flags.in_place,
        from: flags.from,
        effort: flags.effort.unwrap_or_default(),
        keep_metadata: flags.keep_metadata,
        quality,
        max_pixels: flags.max_pixels,
        force: flags.force,
        json,
    }))
}

fn run(command: &Command, out: &mut impl Write) -> io::Result<ExitCode> {
    match command {
        Command::Help => out.write_all(HELP.as_bytes())?,
        Command::Version => writeln!(out, "rupa-image {VERSION}")?,
        Command::Formats { json } => write_formats(out, *json)?,
        Command::Info { files, json } => return write_info(out, files, *json),
        Command::Process(job) => return convert::run(job, out),
    }
    Ok(ExitCode::SUCCESS)
}

fn write_formats(out: &mut impl Write, json: bool) -> io::Result<()> {
    if json {
        out.write_all(b"[")?;
        for (index, format) in Format::ALL.iter().copied().enumerate() {
            let separator = if index == 0 { "" } else { "," };
            let extensions: Vec<String> =
                format.extensions().iter().map(|e| json_string(e)).collect();
            write!(
                out,
                "{separator}{{\"id\":{},\"name\":{},\"mime\":{},\"extensions\":[{}],\"decode\":{},\"encode\":{},\"optimize\":{}}}",
                json_string(format.id()),
                json_string(format.name()),
                json_string(format.mime_type()),
                extensions.join(","),
                can_decode(format),
                can_encode(format),
                can_optimize(format),
            )?;
        }
        return out.write_all(b"]\n");
    }
    let mark = |yes: bool| if yes { "yes" } else { "-" };
    writeln!(
        out,
        "{:<6} {:<8} {:<5} {:<6} {:<9} {:<24} extensions",
        "id", "name", "read", "write", "optimize", "mime"
    )?;
    for &format in Format::ALL {
        writeln!(
            out,
            "{:<6} {:<8} {:<5} {:<6} {:<9} {:<24} {}",
            format.id(),
            format.name(),
            mark(can_decode(format)),
            mark(can_encode(format)),
            mark(can_optimize(format)),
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
    // Opening a directory fails with a different, unclear message on each system.
    if path.is_dir() {
        return Err(io::Error::other("is a directory; name the image files in it instead"));
    }
    let file = File::open(path)?;
    let bytes = file.metadata()?.len();
    let mut head = Vec::new();
    file.take(SNIFF_LEN).read_to_end(&mut head)?;
    Ok(FileInfo { format: format_of_file(path, &head), bytes })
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
                    info.format.map_or_else(|| "null".into(), |f| json_string(f.id())),
                    info.format.map_or_else(|| "null".into(), |f| json_string(f.mime_type())),
                    info.bytes
                ),
                Err(error) => format!("\"error\":{}", json_string(&error.to_string())),
            };
            write!(out, "{separator}{{\"path\":{},{body}}}", json_string(&shown))?;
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
    Ok(if failed { ExitCode::from(EXIT_FAILURE) } else { ExitCode::SUCCESS })
}

#[cfg(test)]
mod tests {
    use super::{Action, Command, Job, parse};
    use rupamotion_image::{Effort, Format};
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<std::ffi::OsString> {
        list.iter().map(Into::into).collect()
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse(args(&[])).unwrap(), Command::Help);
        assert_eq!(parse(args(&["-V"])).unwrap(), Command::Version);
        assert_eq!(parse(args(&["formats", "--json"])).unwrap(), Command::Formats { json: true });
        assert_eq!(
            parse(args(&["info", "a.png", "b.jpg"])).unwrap(),
            Command::Info {
                files: vec![PathBuf::from("a.png"), PathBuf::from("b.jpg")],
                json: false
            }
        );
    }

    #[test]
    fn parses_convert_and_optimize() {
        assert_eq!(
            parse(args(&["convert", "a.bmp", "b.ppm", "--to", "qoi", "-d", "out"])).unwrap(),
            Command::Process(Job {
                action: Action::Convert(Format::Qoi),
                inputs: vec![PathBuf::from("a.bmp"), PathBuf::from("b.ppm")],
                output: None,
                out_dir: Some(PathBuf::from("out")),
                in_place: false,
                from: None,
                effort: Effort::Default,
                keep_metadata: false,
                quality: None,
                max_pixels: None,
                force: false,
                json: false,
            })
        );
        let Command::Process(job) =
            parse(args(&["convert", "x", "-o", "y.TGA", "--from", "bmp", "--force"])).unwrap()
        else {
            panic!("expected convert");
        };
        assert_eq!(
            (job.action, job.from, job.force),
            (Action::Convert(Format::Tga), Some(Format::Bmp), true)
        );
        let Command::Process(job) = parse(args(&[
            "optimize",
            "a.png",
            "b.png",
            "--in-place",
            "-e",
            "max",
            "--keep-metadata",
        ]))
        .unwrap() else {
            panic!("expected optimize");
        };
        assert_eq!(
            (job.action, job.effort, job.in_place, job.keep_metadata),
            (Action::Optimize, Effort::Max, true, true)
        );
        let lossy = |extra: &[&str]| {
            let mut words = vec!["optimize", "a.png", "-d", "out"];
            words.extend_from_slice(extra);
            match parse(args(&words)) {
                Ok(Command::Process(job)) => Ok(job.quality),
                Ok(_) => panic!("expected optimize"),
                Err(e) => Err(e.to_string()),
            }
        };
        assert_eq!(lossy(&[]), Ok(None));
        assert_eq!(lossy(&["--lossy"]), Ok(Some(80)));
        assert_eq!(lossy(&["-q", "65"]), Ok(Some(65)));
        assert_eq!(lossy(&["--lossy", "--quality", "90"]), Ok(Some(90)));
        assert!(lossy(&["-q", "101"]).is_err());
        assert!(parse(args(&["convert", "a.png", "--to", "bmp", "--lossy"])).is_err());
    }

    #[test]
    fn rejects_bad_usage() {
        assert!(parse(args(&["info"])).is_err());
        assert!(parse(args(&["formats", "extra"])).is_err());
        assert!(parse(args(&["explode"])).is_err());
        assert!(parse(args(&["info", "--nope", "a.png"])).is_err());
        assert!(parse(args(&["info", "a.png", "--to", "qoi"])).is_err());
        assert!(parse(args(&["convert", "a.bmp"])).is_err());
        assert!(parse(args(&["convert", "a.bmp", "--to", "nope"])).is_err());
        assert!(parse(args(&["convert", "a.bmp", "--to", "gif"])).is_err());
        assert!(parse(args(&["convert", "a.bmp", "b.bmp", "-o", "c.qoi"])).is_err());
        assert!(parse(args(&["convert", "a.bmp", "-o", "c.unknown"])).is_err());
        assert!(parse(args(&["optimize", "a.png"])).is_err(), "needs a destination");
        assert!(parse(args(&["optimize", "a.png", "--in-place", "-d", "out"])).is_err());
        assert!(parse(args(&["optimize", "a.png", "--in-place", "--to", "png"])).is_err());
        assert!(parse(args(&["convert", "a.png", "--to", "png", "--in-place"])).is_err());
        assert!(parse(args(&["optimize", "a.png", "--in-place", "-e", "extreme"])).is_err());
        assert!(parse(args(&["optimize", "a.png", "--in-place", "--max-pixels", "0"])).is_err());
        assert!(parse(args(&["info", "a.png", "--max-pixels", "9"])).is_err());
    }
}
