//! Build and release automation. Run `cargo xtask` for the list of tasks.

use std::env;
use std::error::Error;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use rupamotion_image::{Format, VERSION, can_decode, can_encode, can_optimize};
use serde_json::{Map, Value, json};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
Usage: cargo xtask <task>

Tasks:
  wasm [--dev]                          Build the WebAssembly module into npm/image/wasm
  size                                  Check the WASM and CLI size budgets
  version [<new-version>]               Check that all versions match, or bump them all
  npm-platform <target> <binary> <dir>  Create a platform npm package for a CLI binary
  npm-prepare                           Add platform optionalDependencies before publishing
";

/// WebAssembly modules, so pages load only the codecs they use: each is
/// `rupamotion-image-wasm` built with one Cargo feature, and reads and writes
/// the formats listed. Every format the Rust crates can read or write must be
/// in one (`cargo xtask wasm` checks). The npm package's index.js and node.js
/// list the same names.
const WASM_MODULES: &[(&str, &[Format])] = &[
    ("basic", &[Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga]),
    ("png", &[Format::Png]),
    ("jpeg", &[Format::Jpeg]),
    ("webp", &[Format::WebP]),
];

/// Gzipped budget for each WASM module. Raising it needs a reason in the pull request.
const WASM_BUDGET_GZIP: u64 = 500 * 1024;
/// What wasm-opt may use: the features rustc enables for wasm32 by default.
/// `--all-features` would also use proposals that engines cannot load yet.
const WASM_FEATURES: [&str; 6] = [
    "--enable-bulk-memory",
    "--enable-multivalue",
    "--enable-mutable-globals",
    "--enable-nontrapping-float-to-int",
    "--enable-reference-types",
    "--enable-sign-ext",
];
/// Release CLI binary budget.
const CLI_BUDGET: u64 = 3 * 1024 * 1024;

const NPM_PACKAGE: &str = "@rupamotion/image";

/// Platforms that get a prebuilt CLI binary. Keep in sync with npm/image/bin/rupa-image.cjs
/// (`cargo xtask version` checks this) and .github/workflows/release.yml.
struct Target {
    triple: &'static str,
    suffix: &'static str,
    os: &'static str,
    cpu: &'static str,
    libc: Option<&'static str>,
}

const TARGETS: &[Target] = &[
    Target {
        triple: "x86_64-pc-windows-msvc",
        suffix: "win32-x64-msvc",
        os: "win32",
        cpu: "x64",
        libc: None,
    },
    Target {
        triple: "aarch64-pc-windows-msvc",
        suffix: "win32-arm64-msvc",
        os: "win32",
        cpu: "arm64",
        libc: None,
    },
    Target {
        triple: "x86_64-apple-darwin",
        suffix: "darwin-x64",
        os: "darwin",
        cpu: "x64",
        libc: None,
    },
    Target {
        triple: "aarch64-apple-darwin",
        suffix: "darwin-arm64",
        os: "darwin",
        cpu: "arm64",
        libc: None,
    },
    Target {
        triple: "x86_64-unknown-linux-gnu",
        suffix: "linux-x64-gnu",
        os: "linux",
        cpu: "x64",
        libc: Some("glibc"),
    },
    Target {
        triple: "x86_64-unknown-linux-musl",
        suffix: "linux-x64-musl",
        os: "linux",
        cpu: "x64",
        libc: Some("musl"),
    },
    Target {
        triple: "aarch64-unknown-linux-gnu",
        suffix: "linux-arm64-gnu",
        os: "linux",
        cpu: "arm64",
        libc: Some("glibc"),
    },
    Target {
        triple: "aarch64-unknown-linux-musl",
        suffix: "linux-arm64-musl",
        os: "linux",
        cpu: "arm64",
        libc: Some("musl"),
    },
];

impl Target {
    fn package_name(&self) -> String {
        format!("{NPM_PACKAGE}-{}", self.suffix)
    }

    fn binary_name(&self) -> &'static str {
        if self.os == "win32" { "rupa-image.exe" } else { "rupa-image" }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["wasm"] => wasm(false),
        ["wasm", "--dev"] => wasm(true),
        ["size"] => size(),
        ["version"] => check_versions(),
        ["version", new] => bump_version(new),
        ["npm-platform", target, binary, dir] => {
            npm_platform(target, Path::new(binary), Path::new(dir))
        }
        ["npm-prepare"] => npm_prepare(),
        [] | ["help" | "-h" | "--help"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("unknown task\n\n{USAGE}").into()),
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn cmd(program: &str, args: &[&str]) -> Result {
    let status = Command::new(program)
        .args(args)
        .current_dir(root())
        .status()
        .map_err(|error| format!("could not run {program}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} {} failed: {status}", args.join(" ")).into())
    }
}

fn cmd_output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

// ---------------------------------------------------------------- wasm

fn wasm(dev: bool) -> Result {
    let root = root();
    let wanted = locked_version("wasm-bindgen")?;
    let installed = cmd_output("wasm-bindgen", &["--version"]).ok_or_else(|| {
        format!("wasm-bindgen is not installed. Run: cargo install wasm-bindgen-cli --version {wanted} --locked")
    })?;
    if installed.split_whitespace().nth(1) != Some(wanted.as_str()) {
        return Err(format!(
            "{installed} does not match wasm-bindgen {wanted} in Cargo.lock. \
             Run: cargo install wasm-bindgen-cli --version {wanted} --locked --force"
        )
        .into());
    }

    // Built elsewhere first: the package keeps its old modules until all the
    // new ones are ready, also when a build fails.
    let target_dir = target_dir()?;
    let staging = target_dir.join("npm-wasm");
    recreate_dir(&staging)?;
    for (name, _) in WASM_MODULES {
        wasm_module(name, dev, &target_dir, &staging)?;
    }
    write_format_list(&staging)?;

    let out_dir = root.join("npm/image/wasm");
    recreate_dir(&out_dir)?;
    for entry in fs::read_dir(&staging)? {
        let entry = entry?;
        fs::copy(entry.path(), out_dir.join(entry.file_name()))?;
    }
    Ok(())
}

fn recreate_dir(dir: &Path) -> Result {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(fs::create_dir_all(dir)?)
}

/// Where Cargo puts what it builds: `target`, unless `CARGO_TARGET_DIR` or a
/// Cargo configuration file says otherwise.
fn target_dir() -> Result<PathBuf> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    metadata
        .get("target_directory")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| "cargo metadata has no target_directory".into())
}

/// Builds the module with Cargo feature `name` into `out_dir/<name>.js` and
/// `out_dir/<name>_bg.wasm`.
fn wasm_module(name: &str, dev: bool, target_dir: &Path, out_dir: &Path) -> Result {
    let profile = if dev { "dev" } else { "wasm" };
    cmd(
        "cargo",
        &[
            "build",
            "--package",
            "rupamotion-image-wasm",
            "--target",
            "wasm32-unknown-unknown",
            "--profile",
            profile,
            "--no-default-features",
            "--features",
            name,
        ],
    )?;

    let profile_dir = if dev { "debug" } else { "wasm" };
    let input = target_dir
        .join("wasm32-unknown-unknown")
        .join(profile_dir)
        .join("rupamotion_image_wasm.wasm");
    let input_str = input.to_string_lossy().into_owned();
    let out_str = out_dir.to_string_lossy().into_owned();
    let mut bindgen = vec![
        "--target",
        "no-modules",
        "--no-typescript",
        "--omit-default-module-path",
        "--out-name",
        name,
        "--out-dir",
        &out_str,
    ];
    if dev {
        bindgen.push("--debug");
    }
    bindgen.push(&input_str);
    cmd("wasm-bindgen", &bindgen)?;
    let glue = out_dir.join(format!("{name}.js"));
    fs::write(&glue, module_factory(&fs::read_to_string(&glue)?)?)?;

    let module = out_dir.join(format!("{name}_bg.wasm"));
    if dev {
        // Debug builds skip wasm-opt to keep iteration fast.
    } else if cmd_output("wasm-opt", &["--version"]).is_some() {
        let module_str = module.to_string_lossy().into_owned();
        let mut args = vec!["-O3", "--strip-debug"];
        args.extend(WASM_FEATURES);
        args.extend([module_str.as_str(), "-o", module_str.as_str()]);
        cmd("wasm-opt", &args)?;
    } else {
        eprintln!("xtask: wasm-opt not found, skipping. Install binaryen for a smaller module.");
    }

    let raw = fs::metadata(&module)?.len();
    println!("wasm {name}: {} ({} gzip)", human(raw), human(gzip_len(&module)?));
    Ok(())
}

/// Turns the script from `wasm-bindgen --target no-modules` into an ES module
/// that exports `create`. The script is one function call whose variables hold
/// the instance; as a function, each call makes an independent instance that
/// can be thrown away. The output for `--target web` has one for good.
fn module_factory(script: &str) -> Result<String> {
    let body = script
        .trim()
        .strip_prefix("let wasm_bindgen = (function(exports) {")
        .filter(|body| body.ends_with("})({ __proto__: null });"))
        .ok_or("wasm-bindgen changed its no-modules output; update module_factory in xtask")?;
    Ok(format!(
        "/** Makes a new instance: call it with the module to start it, then use its members. */\n\
         export const create = () => (function(exports) {{{body}\n"
    ))
}

/// Writes `formats.js`: every known format with what the package can do with
/// it, and the module that handles each, so listing formats and choosing a
/// module need no WebAssembly.
fn write_format_list(out_dir: &Path) -> Result {
    let module_of = |format: Format| {
        WASM_MODULES.iter().find(|(_, formats)| formats.contains(&format)).map(|(name, _)| *name)
    };
    let mut formats = Vec::new();
    let mut modules = Map::new();
    for &format in Format::ALL {
        let supported = can_decode(format) || can_encode(format);
        match module_of(format) {
            Some(name) => {
                modules.insert(format.id().to_owned(), json!(name));
            }
            None if supported => {
                return Err(format!("{} has a codec but no WASM module", format.name()).into());
            }
            None => {}
        }
        formats.push(json!({
            "id": format.id(),
            "name": format.name(),
            "mime": format.mime_type(),
            "extensions": format.extensions(),
            "decode": can_decode(format),
            "encode": can_encode(format),
            "optimize": can_optimize(format),
        }));
    }
    let text = format!(
        "// Generated by `cargo xtask wasm`: do not edit.\n\n\
         /** Every known format, with what this package can do with it. */\n\
         export const FORMATS = {};\n\n\
         /** The WebAssembly module that reads and writes each supported format. */\n\
         export const MODULES = {};\n\n\
         /** Version of the Rust crates the modules were built from. */\n\
         export const VERSION = {};\n",
        serde_json::to_string_pretty(&formats)?,
        serde_json::to_string_pretty(&modules)?,
        serde_json::to_string(VERSION)?,
    );
    fs::write(out_dir.join("formats.js"), text)?;
    Ok(())
}

fn locked_version(package: &str) -> Result<String> {
    let lock = fs::read_to_string(root().join("Cargo.lock")).map_err(|error| {
        format!("could not read Cargo.lock ({error}); run `cargo generate-lockfile`")
    })?;
    let needle = format!("name = \"{package}\"\nversion = \"");
    let start = lock.find(&needle).ok_or_else(|| format!("{package} is not in Cargo.lock"))?;
    let rest = lock.get(start + needle.len()..).unwrap_or_default();
    rest.split('"').next().map(str::to_owned).ok_or_else(|| "malformed Cargo.lock".into())
}

// ---------------------------------------------------------------- size

fn size() -> Result {
    let root = root();
    let mut over = Vec::new();

    for (name, _) in WASM_MODULES {
        let module = root.join(format!("npm/image/wasm/{name}_bg.wasm"));
        if !module.exists() {
            return Err(
                format!("{} not found; run `cargo xtask wasm` first", module.display()).into()
            );
        }
        let wasm = gzip_len(&module)?;
        println!("wasm {name:<6} (gzip): {:>10} / {}", human(wasm), human(WASM_BUDGET_GZIP));
        if wasm > WASM_BUDGET_GZIP {
            over.push(*name);
        }
    }

    let exe = if cfg!(windows) { "rupa-image.exe" } else { "rupa-image" };
    let cli = target_dir()?.join("release").join(exe);
    if cli.exists() {
        let len = fs::metadata(&cli)?.len();
        println!("cli:                {:>10} / {}", human(len), human(CLI_BUDGET));
        if len > CLI_BUDGET {
            over.push("cli");
        }
    } else {
        println!(
            "cli:                skipped, build it with `cargo build --release -p rupamotion-image-cli`"
        );
    }

    if over.is_empty() { Ok(()) } else { Err(format!("over budget: {}", over.join(", ")).into()) }
}

fn gzip_len(path: &Path) -> Result<u64> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&fs::read(path)?)?;
    Ok(u64::try_from(encoder.finish()?.len())?)
}

#[allow(clippy::cast_precision_loss)]
fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

// ---------------------------------------------------------------- versions

fn workspace_version() -> Result<String> {
    let manifest = fs::read_to_string(root().join("Cargo.toml"))?;
    let mut in_section = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[workspace.package]";
        } else if in_section && line.starts_with("version") {
            return line
                .split('"')
                .nth(1)
                .map(str::to_owned)
                .ok_or_else(|| "malformed version".into());
        }
    }
    Err("no version in [workspace.package]".into())
}

fn read_json(path: &Path) -> Result<Map<String, Value>> {
    match serde_json::from_str(&fs::read_to_string(path)?)? {
        Value::Object(map) => Ok(map),
        _ => Err(format!("{} is not a JSON object", path.display()).into()),
    }
}

fn write_json(path: &Path, map: Map<String, Value>) -> Result {
    let mut text = serde_json::to_string_pretty(&Value::Object(map))?;
    text.push('\n');
    fs::write(path, text)?;
    Ok(())
}

fn check_versions() -> Result {
    let root = root();
    let version = workspace_version()?;
    let mut problems = Vec::new();

    let package_json = root.join("npm/image/package.json");
    let npm_version =
        read_json(&package_json)?.get("version").and_then(Value::as_str).map(str::to_owned);
    if npm_version.as_deref() != Some(version.as_str()) {
        problems.push(format!(
            "npm/image/package.json has version {npm_version:?}, Cargo.toml has {version}"
        ));
    }

    // Generated and not in Git, so it may be missing, or left from an older build.
    if let Ok(formats) = fs::read_to_string(root.join("npm/image/wasm/formats.js")) {
        let built = built_version(&formats);
        if built != Some(version.as_str()) {
            problems.push(format!(
                "npm/image/wasm was built from version {built:?}, Cargo.toml has {version}; \
                 run `cargo xtask wasm`"
            ));
        }
    }

    let shim = fs::read_to_string(root.join("npm/image/bin/rupa-image.cjs"))?;
    for target in TARGETS {
        if !shim.contains(&format!("\"{}\"", target.suffix)) {
            problems.push(format!(
                "npm/image/bin/rupa-image.cjs does not map platform {}",
                target.suffix
            ));
        }
    }

    if problems.is_empty() {
        println!("all versions are {version}");
        Ok(())
    } else {
        Err(problems.join("\n").into())
    }
}

/// The version in a `formats.js` that [`write_format_list`] wrote.
fn built_version(formats: &str) -> Option<&str> {
    let line = formats.lines().find_map(|line| line.strip_prefix("export const VERSION = \""))?;
    line.strip_suffix("\";")
}

fn bump_version(new: &str) -> Result {
    let valid = new.split_once('-').map_or(new, |(core, _)| core).split('.').count() == 3
        && new
            .split_once('-')
            .map_or(new, |(core, _)| core)
            .split('.')
            .all(|part| part.parse::<u64>().is_ok());
    if !valid {
        return Err(format!("'{new}' is not a semantic version like 1.2.3 or 1.2.3-beta.1").into());
    }
    let root = root();
    let old = workspace_version()?;

    let manifest_path = root.join("Cargo.toml");
    let manifest = fs::read_to_string(&manifest_path)?;
    let from = format!("version = \"{old}\"");
    let to = format!("version = \"{new}\"");
    let updated: Vec<String> = manifest
        .lines()
        .map(|line| {
            let internal =
                line.trim_start().starts_with("version") || line.contains("path = \"crates/");
            if internal { line.replace(&from, &to) } else { line.to_owned() }
        })
        .collect();
    fs::write(&manifest_path, updated.join("\n") + "\n")?;

    let package_json = root.join("npm/image/package.json");
    let mut map = read_json(&package_json)?;
    map.insert("version".into(), json!(new));
    write_json(&package_json, map)?;

    cmd("cargo", &["update", "--workspace", "--quiet"])?;
    println!("bumped {old} -> {new}; add a CHANGELOG.md entry before tagging v{new}");
    Ok(())
}

// ---------------------------------------------------------------- npm

fn npm_platform(triple: &str, binary: &Path, dir: &Path) -> Result {
    let target = TARGETS
        .iter()
        .find(|target| target.triple == triple)
        .ok_or_else(|| format!("unknown target {triple}"))?;
    let version = workspace_version()?;

    let bin_dir = dir.join("bin");
    fs::create_dir_all(&bin_dir)?;
    let dest = bin_dir.join(target.binary_name());
    fs::copy(binary, &dest)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o755))?;
    }

    let mut package = json!({
        "name": target.package_name(),
        "version": version,
        "description": format!("The rupa-image binary for {} {}. Installed automatically by {NPM_PACKAGE}.", target.os, target.cpu),
        "license": "MIT",
        "repository": { "type": "git", "url": "git+https://github.com/rupamotion/image.git", "directory": "npm/image" },
        "os": [target.os],
        "cpu": [target.cpu],
        "files": ["bin/", "LICENSE"],
        "preferUnplugged": true,
    });
    if let (Some(libc), Value::Object(map)) = (target.libc, &mut package) {
        map.insert("libc".into(), json!([libc]));
    }
    let Value::Object(map) = package else { unreachable!() };
    write_json(&dir.join("package.json"), map)?;
    fs::write(
        dir.join("README.md"),
        format!(
            "# {}\n\nThe `rupa-image` binary for {} {}. Install [`{NPM_PACKAGE}`](https://www.npmjs.com/package/{NPM_PACKAGE}) instead.\n",
            target.package_name(),
            target.os,
            target.cpu
        ),
    )?;
    fs::copy(root().join("LICENSE"), dir.join("LICENSE"))?;
    println!("{}: npm publish {} --access public", target.package_name(), npm_path(dir));
    Ok(())
}

/// `dir` as npm needs it: without a leading `./`, `out/x` means the GitHub
/// repository `x` of the user `out`.
fn npm_path(dir: &Path) -> String {
    let path = dir.to_string_lossy();
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.into_owned() };
    if dir.is_absolute() || path.starts_with("./") || path.starts_with("../") {
        path
    } else {
        format!("./{path}")
    }
}

fn npm_prepare() -> Result {
    let version = workspace_version()?;
    let package_json = root().join("npm/image/package.json");
    let mut map = read_json(&package_json)?;
    let deps: Map<String, Value> =
        TARGETS.iter().map(|target| (target.package_name(), json!(version))).collect();
    map.insert("version".into(), json!(version));
    map.insert("optionalDependencies".into(), Value::Object(deps));
    write_json(&package_json, map)?;
    println!("{NPM_PACKAGE} {version}: added {} platform packages", TARGETS.len());
    println!("publish those first, then: npm publish ./npm/image --access public");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{built_version, module_factory, npm_path};
    use std::path::Path;

    #[test]
    fn npm_paths_never_look_like_a_repository() {
        assert_eq!(npm_path(Path::new("out/linux")), "./out/linux");
        assert_eq!(npm_path(Path::new("./out")), "./out");
        assert_eq!(npm_path(Path::new("../out")), "../out");
        let absolute = std::env::temp_dir();
        assert!(!npm_path(&absolute).starts_with('.'));
    }

    #[test]
    fn reads_the_version_the_modules_were_built_from() {
        let formats = "export const MODULES = {};\n\nexport const VERSION = \"1.2.3\";\n";
        assert_eq!(built_version(formats), Some("1.2.3"));
        assert_eq!(built_version(""), None);
    }

    #[test]
    fn wraps_only_the_script_it_knows() {
        let script = "let wasm_bindgen = (function(exports) {\n    x;\n})({ __proto__: null });\n";
        let module = module_factory(script).unwrap();
        assert!(module.contains("export const create = () => (function(exports) {\n    x;\n})("));
        assert!(module_factory("export function init() {}").is_err());
    }
}
