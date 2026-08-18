mod attestation;
mod build_env;
mod certificate_error;
mod download;
mod emulator;
mod prebuilt;
mod rustup;
mod sdk;
mod target;
mod toolchain;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::builder::PossibleValuesParser;
use clap::{ArgGroup, Args, Parser, Subcommand, ValueEnum};

use build_env::BuildEnv;
use target::Target;

#[derive(Parser)]
#[command(
    name = "cargo-ohos",
    bin_name = "cargo ohos",
    version,
    about,
    disable_help_subcommand = true,
    after_help = cargo_commands_help()
)]
struct Cli {
    #[arg(value_parser = ["ohos"], hide = true)]
    _subcommand_name: Option<String>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print the environment and run nothing.
    Env {
        #[command(flatten)]
        options: CliOptions,
        #[arg(long, value_enum, default_value_t = Format::Json)]
        format: Format,
    },
    /// Download and set up the OpenHarmony toolchain.
    Init {
        #[command(subcommand)]
        command: InitCmd,
    },
    /// Run OpenHarmony emulators in QEMU.
    Emulator {
        #[command(subcommand)]
        command: emulator::EmulatorCmd,
    },
    #[command(external_subcommand)]
    Cargo(Vec<OsString>),
}

#[derive(Subcommand)]
enum InitCmd {
    /// Download and cache the OpenHarmony SDK.
    #[command(group(ArgGroup::new("release").required(true).args(["version", "api", "list"])))]
    Sdk {
        /// OpenHarmony SDK version (or prefix), e.g. `6.0.0.1`.
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
        /// OpenHarmony API level, e.g. `20`. Installs the newest SDK providing it.
        #[arg(long, value_name = "LEVEL")]
        api: Option<u32>,
        /// List the SDK versions the mirror publishes and exit.
        #[arg(long)]
        list: bool,
        /// SDK components to install, comma separated, or `all` (the default).
        /// hvigor refuses to build unless every component is present, so narrowing
        /// this only suits a cross-compile: `native`, which is always needed, holds
        /// the clang toolchain and the sysroot, `toolchains` holds `hdc`.
        #[arg(
            long,
            value_name = "COMPONENTS",
            value_delimiter = ',',
            default_value = sdk::ALL_COMPONENTS,
            value_parser = PossibleValuesParser::new(
                [sdk::ALL_COMPONENTS].into_iter().chain(sdk::COMPONENTS.iter().copied())
            )
        )]
        components: Vec<String>,
    },
    /// Download and cache the OpenHarmony emulator image of the host's architecture for QEMU.
    Emulator {
        /// The device type the image is built for.
        #[arg(long, value_enum, default_value_t = emulator::Device::Phone)]
        device: emulator::Device,
        /// List the images this version of cargo-ohos can install and exit.
        #[arg(long, conflicts_with = "device")]
        list: bool,
    },
}

#[derive(Args, Default)]
struct CliOptions {
    /// Rust triple (`aarch64-unknown-linux-ohos`) or short arch (`aarch64`, `armv7`, `x86_64`).
    /// Defaults to `$CARGO_BUILD_TARGET`, or `aarch64-unknown-linux-ohos`.
    #[arg(short, long)]
    target: Option<String>,
    /// The `native` directory of the OpenHarmony SDK.
    #[arg(long)]
    sdk: Option<PathBuf>,
    /// An OpenHarmony LLVM toolchain to use instead of the SDK's: the `llvm`
    /// directory of an unpacked prebuilt (see openharmony-rs/ohos-llvm-toolchains).
    /// The sysroot still comes from the SDK. Defaults to `$OHOS_LLVM`.
    #[arg(long)]
    llvm: Option<PathBuf>,
    /// Download and cache the newest matching LLVM toolchain release, for example `19`.
    /// Defaults to `$CARGO_OHOS_DOWNLOAD_PREBUILT`.
    #[arg(long, value_name = "VERSION", conflicts_with = "llvm")]
    download_prebuilt: Option<String>,
    /// With --llvm, keep the target flags in `TARGET_CFLAGS`/`TARGET_CXXFLAGS`
    /// instead of folding them into the `CC`/`CXX` values. The default folds
    /// them in so that build systems which re-synthesize compiler command
    /// lines (autoconf probes, SpiderMonkey's moz.configure) still target OHOS.
    #[arg(long)]
    no_inline_flags: bool,
    /// Fail if the SDK's API level (`apiVersion` in its `oh-uni-package.json`)
    /// is below N.
    #[arg(long, value_name = "N")]
    min_api: Option<u32>,
    /// `--emulator[=NAME]`, which only the cargo commands running target binaries take.
    #[arg(skip)]
    emulator: Option<Option<String>>,
}

#[derive(Copy, Clone, ValueEnum)]
enum Format {
    Json,
    Sh,
    Powershell,
}

struct Options {
    target: String,
    sdk: Option<PathBuf>,
    llvm: Option<PathBuf>,
    download_prebuilt: Option<String>,
    no_inline_flags: bool,
    min_api: Option<u32>,
    emulator: Option<Option<String>>,
    manifest_path: Option<PathBuf>,
}

impl TryFrom<CliOptions> for Options {
    type Error = String;

    fn try_from(cli: CliOptions) -> Result<Self, String> {
        let (llvm, download_prebuilt) = resolve_toolchain_source(
            cli.llvm,
            cli.download_prebuilt,
            std::env::var_os("OHOS_LLVM").map(PathBuf::from),
            std::env::var("CARGO_OHOS_DOWNLOAD_PREBUILT")
                .ok()
                .filter(|value| !value.is_empty()),
        )?;
        if let Some(version) = &download_prebuilt {
            prebuilt::validate_version(version)?;
        }
        Ok(Self {
            target: resolve_target(cli.target),
            sdk: cli.sdk,
            llvm,
            download_prebuilt,
            no_inline_flags: cli.no_inline_flags,
            min_api: cli.min_api,
            emulator: cli.emulator,
            manifest_path: None,
        })
    }
}

fn resolve_toolchain_source(
    explicit_llvm: Option<PathBuf>,
    explicit_download: Option<String>,
    env_llvm: Option<PathBuf>,
    env_download: Option<String>,
) -> Result<(Option<PathBuf>, Option<String>), String> {
    match (explicit_llvm, explicit_download) {
        (Some(_), Some(_)) => Err(
            "`--llvm` and `--download-prebuilt` select different LLVM toolchains and cannot be used together"
                .to_owned(),
        ),
        (Some(llvm), None) => Ok((Some(llvm), None)),
        (None, Some(download)) => Ok((None, Some(download))),
        (None, None) => match (env_llvm, env_download) {
            (Some(_), Some(_)) => Err(
                "$OHOS_LLVM and $CARGO_OHOS_DOWNLOAD_PREBUILT are both set; unset one of them"
                    .to_owned(),
            ),
            (llvm, download) => Ok((llvm, download)),
        },
    }
}

impl Options {
    fn derive_build_env(&self) -> Result<BuildEnv, String> {
        let target = Target::parse(&self.target).map_err(|e| e.to_string())?;
        let mut config = build_env::Config::new(target);
        config.sdk = self.sdk.clone();
        config.llvm = match &self.download_prebuilt {
            Some(version) => {
                // Validate the SDK before starting a potentially large download.
                let sdk = sdk::Sdk::discover(self.sdk.as_deref()).map_err(|e| e.to_string())?;
                check_min_api(&sdk, self.min_api)?;
                Some(prebuilt::resolve(version)?)
            }
            None => self.llvm.clone(),
        };
        config.no_inline_flags = self.no_inline_flags;
        config.manifest_path = self.manifest_path.clone();
        let build_env = build_env::derive(&config).map_err(|e| e.to_string())?;
        check_min_api(&build_env.sdk, self.min_api)?;
        Ok(build_env)
    }
}

fn check_min_api(sdk: &sdk::Sdk, min_api: Option<u32>) -> Result<(), String> {
    let Some(min) = min_api else {
        return Ok(());
    };
    match sdk.api_version {
        Some(api) if api >= min => Ok(()),
        Some(api) => Err(format!(
            "The OpenHarmony SDK at {} has API level {api}, but --min-api requires at least {min}",
            sdk.native_root.display()
        )),
        None => Err(format!(
            "--min-api {min} was given, but the SDK at {} does not declare an API level \
             (missing or unreadable oh-uni-package.json)",
            sdk.native_root.display()
        )),
    }
}

const DEFAULT_TARGET: &str = "aarch64-unknown-linux-ohos";

fn resolve_target(explicit: Option<String>) -> String {
    explicit
        .or_else(|| std::env::var("CARGO_BUILD_TARGET").ok())
        .unwrap_or_else(|| {
            // stderr: the stdout of `env --format sh` is meant to be eval'd.
            eprintln!(
                "note: no target given, defaulting to {DEFAULT_TARGET} \
                 (override with --target or $CARGO_BUILD_TARGET)"
            );
            DEFAULT_TARGET.to_owned()
        })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

const CARGO_SUBCOMMANDS: &[&str] = &[
    "b", "bench", "build", "c", "check", "clippy", "d", "doc", "fix", "r", "run", "rustc", "t",
    "test",
];

fn cargo_commands_help() -> String {
    format!(
        "Cargo commands:\n  {}\n\nThese run the matching cargo command with the OpenHarmony \
         cross-compilation environment set up, e.g. `cargo ohos build --release`. See \
         `cargo ohos build --help` for the extra options they accept.",
        CARGO_SUBCOMMANDS.join(", ")
    )
}

const TEST_RUNNER: &str = "ohos-test-runner";
/// Tells the test runner which device to run on.
pub const TEST_RUNNER_HDC_TARGET: &str = "OHOS_TEST_RUNNER_HDC_TARGET";
/// Tells the test runner which hdc server to use, which cannot reach a local emulator.
const TEST_RUNNER_HDC_SERVER: &str = "OHOS_TEST_RUNNER_HDC_SERVER";
/// Tells the test runner which libraries to send to the device alongside the binary.
const TEST_RUNNER_RUNTIME_LIBRARIES: &str = "OHOS_TEST_RUNNER_RUNTIME_LIBRARIES";
/// Major, minor, patch.
const REQUIRED_TEST_RUNNER_VERSION: (u64, u64, u64) = (0, 1, 5);

fn run(cli: Cli) -> Result<ExitCode, String> {
    let args = match cli.command {
        Cmd::Env { options, format } => {
            let options = Options::try_from(options)?;
            let build_env = options.derive_build_env()?;
            emit(&build_env, format);
            return Ok(ExitCode::SUCCESS);
        }
        Cmd::Init { command } => {
            run_init(command)?;
            return Ok(ExitCode::SUCCESS);
        }
        Cmd::Emulator { command } => return emulator::run(command),
        Cmd::Cargo(args) => args,
    };
    let (options, rest) = split_cargo_args(args)?;
    let name = match rest.first().map(|s| s.to_string_lossy()) {
        Some(name) if CARGO_SUBCOMMANDS.contains(&name.as_ref()) => name.into_owned(),
        _ => {
            return Err(format!(
                "unsupported cargo subcommand. Supported: {}",
                CARGO_SUBCOMMANDS.join(", ")
            ))
        }
    };

    if wants_cargo_help(&rest) {
        let mut argv: Vec<OsString> = vec!["cargo".into()];
        argv.extend(rest);
        let code = spawn(None, &argv)?;
        print_ohos_options_help(&name);
        return Ok(code);
    }
    if options.emulator.is_some() && !runs_target_binaries(&name, &rest) {
        if !takes_emulator(&name) {
            return Err(format!(
                "`--emulator` picks where `cargo ohos run`, `test` and `bench` run the binaries, \
                 and `cargo ohos {name}` runs none"
            ));
        }
        eprintln!("note: ignoring `--emulator`, as `--no-run` runs no binaries");
    }

    let mut options = Options::try_from(options)?;
    options.manifest_path = manifest_path(&rest);
    let mut build_env = options.derive_build_env()?;
    rustup::ensure_target(&build_env.target.rust_triple)?;

    let runner_var = format!(
        "CARGO_TARGET_{}_RUNNER",
        build_env.target.rust_triple_upper()
    );
    if runs_target_binaries(&name, &rest) {
        let runner = match std::env::var_os(&runner_var) {
            // The runner is the user's choice, we only recognize our own to version-check it.
            Some(configured) => configured_test_runner(&configured),
            None => {
                let Some(runner) = find_in_path(TEST_RUNNER) else {
                    return Err(format!(
                        "`cargo ohos {name}` runs binaries on a connected device, which needs \
                         `{TEST_RUNNER}`. Install it with `cargo install --locked {TEST_RUNNER}`."
                    ));
                };
                build_env
                    .env
                    .insert(runner_var, runner.to_string_lossy().into_owned());
                Some(runner)
            }
        };
        if let Some(runner) = &runner {
            check_test_runner_version(runner)?;
        }
        let requested = options.emulator.as_ref().map(Option::as_deref);
        match (requested, hdc_device_configured()) {
            (Some(_), Some(variable)) => {
                return Err(format!(
                    "`--emulator` conflicts with ${variable}, which selects the device already"
                ))
            }
            (requested, None) => {
                if let Some(key) = emulator::select_for_target(build_env.target.arch, requested)? {
                    build_env.env.insert(TEST_RUNNER_HDC_TARGET.to_owned(), key);
                }
            }
            (None, Some(_)) => {}
        }
        if !build_env.runtime_libraries.is_empty() {
            let paths = build_env
                .runtime_libraries
                .iter()
                .map(|library| &library.path);
            let value = std::env::join_paths(paths).map_err(|source| {
                format!("The runtime library paths cannot be joined for the test runner: {source}")
            })?;
            build_env.env.insert(
                TEST_RUNNER_RUNTIME_LIBRARIES.to_owned(),
                value.to_string_lossy().into_owned(),
            );
        }
    }

    let mut argv: Vec<OsString> = vec!["cargo".into()];
    argv.extend(rest);
    // The commandline may contain a `--` seperator, so we insert `--target` directly
    // after the subcommand.
    argv.insert(
        2,
        format!("--target={}", build_env.target.rust_triple).into(),
    );
    spawn(Some(&build_env), &argv)
}

fn run_init(command: InitCmd) -> Result<(), String> {
    match command {
        InitCmd::Sdk {
            version,
            api,
            list,
            components,
        } => {
            if list {
                return print_sdk_versions();
            }
            let request = match (version, api) {
                (Some(version), _) => sdk::Request::Version(version),
                (None, Some(api)) => sdk::Request::Api(api),
                (None, None) => unreachable!("clap requires --version, --api or --list"),
            };
            let sdk = sdk::Sdk::download(&request, &sdk::Components::new(components))?;
            print_sdk_instructions(&sdk);
            Ok(())
        }
        InitCmd::Emulator { device, list } => emulator::init(device, list),
    }
}

fn print_sdk_versions() -> Result<(), String> {
    println!("{:<10} API LEVEL", "VERSION");
    for (version, api) in sdk::available()? {
        let api = api.map_or_else(|| "unknown".to_owned(), |api| api.to_string());
        println!("{version:<10} {api}");
    }
    Ok(())
}

fn print_sdk_instructions(sdk: &sdk::Sdk) {
    let native = sdk.native_root.display();
    match (&sdk.version, sdk.api_version) {
        (Some(version), Some(api)) => {
            println!("OpenHarmony SDK {version} (API {api}) installed at:")
        }
        _ => println!("OpenHarmony SDK installed at:"),
    }
    println!("  {native}");
    println!();
    let selected = sdk::Sdk::discover(None).ok().map(|sdk| sdk.native_root);
    println!("{}", selection_note(&sdk.native_root, selected.as_deref()));
    print_env_hint("OHOS_SDK_NATIVE", &sdk.native_root);
    if let Some(root) = ohos_base_sdk_home(sdk) {
        println!();
        println!("hvigor wants the SDK root to package OpenHarmony apps:");
        print_env_hint("OHOS_BASE_SDK_HOME", &root);
    }
    println!();
    println!("Or pass it on each invocation with:");
    println!("  cargo ohos build --sdk \"{native}\"");
}

/// How to use the SDK at `installed`, given the SDK cargo-ohos currently `selected`, if any.
fn selection_note(installed: &Path, selected: Option<&Path>) -> String {
    match selected {
        Some(selected) if selected == installed => {
            "cargo-ohos will pick this up on its own. To point other tools at it:".to_owned()
        }
        Some(selected) => format!(
            "cargo-ohos currently selects the SDK at {}. To use this one instead, set \
             OHOS_SDK_NATIVE:",
            selected.display()
        ),
        None => "To use it, set OHOS_SDK_NATIVE:".to_owned(),
    }
}

fn print_env_hint(name: &str, value: &Path) {
    let value = value.display().to_string();
    if cfg!(windows) {
        // PowerShell escapes a quote in a single-quoted string by doubling it.
        let quoted = value.replace('\'', "''");
        println!(
            "  PowerShell:   [Environment]::SetEnvironmentVariable('{name}', '{quoted}', 'User')"
        );
        println!("  cmd.exe:      setx {name} \"{value}\"");
        println!("  this session: $env:{name} = '{quoted}'");
    } else {
        println!("  add to your shell profile: export {name}=\"{value}\"");
    }
}

/// hvigor looks for `<root>/<api level>/<component>` and ignores components that
/// sit anywhere else, which is the layout `init sdk` writes. The hint is only
/// worth printing once the components an app build needs are actually there.
fn ohos_base_sdk_home(sdk: &sdk::Sdk) -> Option<PathBuf> {
    let api_level_dir = sdk.native_root.parent()?;
    sdk::COMPONENTS
        .iter()
        .all(|component| api_level_dir.join(component).is_dir())
        .then(|| api_level_dir.parent())
        .flatten()
        .map(Path::to_path_buf)
}

fn wants_cargo_help(rest: &[OsString]) -> bool {
    rest.iter()
        .take_while(|arg| arg.as_os_str() != "--")
        .any(|arg| arg == "--help" || arg == "-h")
}

fn print_ohos_options_help(name: &str) {
    let mut cmd = CliOptions::augment_args(clap::Command::new("cargo-ohos"))
        .disable_help_flag(true)
        .help_template("{options}");
    if takes_emulator(name) {
        cmd = cmd.arg(
            clap::Arg::new("emulator")
                .long("emulator")
                .value_name("NAME")
                .num_args(0..=1)
                .require_equals(true)
                .help(
                    "Run the binaries on this emulator, which is started if need be. Without \
                     the option, they run on the only connected device or running emulator of \
                     the target's architecture, unless $OHOS_TEST_RUNNER_HDC_TARGET selects a \
                     device. Of several, you are asked to pick one.",
                ),
        );
    }
    println!(
        "\nOptions handled by `cargo ohos {name}` itself and not passed on to cargo:\n{}",
        cmd.render_help()
    );
}

/// Whether the cargo subcommand `name` can run target binaries, and so takes `--emulator`.
fn takes_emulator(name: &str) -> bool {
    matches!(name, "r" | "run" | "t" | "test" | "bench")
}

fn runs_target_binaries(name: &str, rest: &[OsString]) -> bool {
    takes_emulator(name)
        && !rest
            .iter()
            .take_while(|arg| arg.as_os_str() != "--")
            .any(|arg| arg == "--no-run" || arg == "--help" || arg == "-h")
}

/// The variable selecting the device or hdc server for the test runner, if the user set one.
fn hdc_device_configured() -> Option<&'static str> {
    [TEST_RUNNER_HDC_TARGET, TEST_RUNNER_HDC_SERVER]
        .into_iter()
        .find(|variable| std::env::var_os(variable).is_some_and(|value| !value.is_empty()))
}

/// The configured runner, if it is an `ohos-test-runner` we can version-check.
///
/// Cargo reads the variable as a command line, so the program is the first word.
fn configured_test_runner(configured: &OsStr) -> Option<PathBuf> {
    let program = PathBuf::from(configured.to_str()?.split_whitespace().next()?);
    (program.file_stem()? == TEST_RUNNER).then_some(program)
}

/// Rejects a test runner older than [`REQUIRED_TEST_RUNNER_VERSION`].
///
/// Older runners ignore the runtime libraries and leave them on the host, so a binary linked
/// with an external toolchain either fails to start with `symbol not found` errors, or happens
/// to work against the device's own C++ runtime.
fn check_test_runner_version(runner: &Path) -> Result<(), String> {
    let (major, minor, patch) = REQUIRED_TEST_RUNNER_VERSION;
    let reason = format!(
        "`cargo ohos` requires {TEST_RUNNER} {major}.{minor}.{patch} or newer. Update it with \
         `cargo install --locked {TEST_RUNNER}`."
    );
    let found = Command::new(runner)
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| parse_version(&String::from_utf8_lossy(&output.stdout)));
    match found {
        // Versions before 0.1.2 do not support `--version`.
        None => Err(format!(
            "Could not determine the version of `{}`: {reason}",
            runner.display()
        )),
        Some(found) if found < REQUIRED_TEST_RUNNER_VERSION => {
            let (major, minor, patch) = found;
            Err(format!(
                "`{}` is version {major}.{minor}.{patch}: {reason}",
                runner.display()
            ))
        }
        Some(_) => Ok(()),
    }
}

/// Parses the version out of a `<program> <version>` line, ignoring any pre-release suffix.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let token = text.lines().next()?.split_whitespace().next_back()?;
    let mut components = token.split(['-', '+']).next()?.split('.');
    let major = components.next()?.parse().ok()?;
    let minor = components.next()?.parse().ok()?;
    let patch = components.next().unwrap_or("0").parse().ok()?;
    components.next().is_none().then_some((major, minor, patch))
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).find_map(|dir| {
        if dir.as_os_str().is_empty() {
            return None;
        }
        let mut candidate = dir.join(name);
        if cfg!(windows) {
            candidate.set_extension("exe");
        }
        candidate.is_file().then_some(candidate)
    })
}

fn split_cargo_args(args: Vec<OsString>) -> Result<(CliOptions, Vec<OsString>), String> {
    let mut rest = Vec::new();
    let mut options = CliOptions::default();

    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy().into_owned();
        // Everything after `--` belongs to cargo or the target binary.
        if text == "--" {
            rest.push(arg);
            rest.extend(it);
            break;
        }
        let mut take = |name: &str| -> Result<OsString, String> {
            it.next()
                .ok_or_else(|| format!("missing value after `{name}`"))
        };
        match text.as_str() {
            "-t" | "--target" => {
                options.target = Some(take("--target")?.to_string_lossy().into_owned())
            }
            "--sdk" => options.sdk = Some(PathBuf::from(take("--sdk")?)),
            "--llvm" => options.llvm = Some(PathBuf::from(take("--llvm")?)),
            "--download-prebuilt" => {
                options.download_prebuilt =
                    Some(take("--download-prebuilt")?.to_string_lossy().into_owned())
            }
            "--no-inline-flags" => options.no_inline_flags = true,
            "--emulator" => options.emulator = Some(None),
            "--min-api" => {
                options.min_api = Some(parse_min_api(&take("--min-api")?.to_string_lossy())?)
            }
            _ => {
                if let Some(v) = text.strip_prefix("--target=") {
                    options.target = Some(v.to_owned());
                } else if let Some(v) = text.strip_prefix("--download-prebuilt=") {
                    options.download_prebuilt = Some(v.to_owned());
                } else if let Some(v) = text.strip_prefix("--min-api=") {
                    options.min_api = Some(parse_min_api(v)?);
                } else if let Some(v) = text.strip_prefix("--emulator=") {
                    options.emulator = Some(Some(v.to_owned()));
                } else {
                    rest.push(arg);
                }
            }
        }
    }

    Ok((options, rest))
}

/// The `--manifest-path` of the cargo command line, if any.
fn manifest_path(cargo_args: &[OsString]) -> Option<PathBuf> {
    let mut args = cargo_args.iter().take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        if arg == "--manifest-path" {
            return args.next().map(PathBuf::from);
        }
        if let Some(path) = arg
            .to_str()
            .and_then(|a| a.strip_prefix("--manifest-path="))
        {
            return Some(PathBuf::from(path));
        }
    }
    None
}

fn parse_min_api(value: &str) -> Result<u32, String> {
    value
        .parse()
        .map_err(|_| format!("invalid API level after `--min-api`: `{value}`"))
}

// Pure: only the tool's own values, independent of the ambient environment,
// so `env` output can be cached or evaluated repeatedly. The cargo
// subcommands fold ambient flags in via `passthrough_env` instead.
fn resolved_env(build_env: &BuildEnv) -> BTreeMap<String, String> {
    let mut env = build_env.env.clone();
    env.insert(
        "CARGO_ENCODED_RUSTFLAGS".to_owned(),
        build_env.flags.rustflags.join("\u{1f}"),
    );
    env
}

fn ambient_rustflags() -> Vec<String> {
    if let Ok(encoded) = std::env::var("CARGO_ENCODED_RUSTFLAGS") {
        encoded
            .split('\u{1f}')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    } else if let Ok(plain) = std::env::var("RUSTFLAGS") {
        plain.split_whitespace().map(str::to_owned).collect()
    } else {
        Vec::new()
    }
}

fn passthrough_env(build_env: &BuildEnv) -> BTreeMap<String, String> {
    let mut env = resolved_env(build_env);

    let ambient = ambient_rustflags();
    let tool_rustflags = &build_env.flags.rustflags;
    let rustflags = if contains_sequence(&ambient, tool_rustflags) {
        ambient
    } else {
        tool_rustflags.iter().cloned().chain(ambient).collect()
    };
    env.insert(
        "CARGO_ENCODED_RUSTFLAGS".to_owned(),
        rustflags.join("\u{1f}"),
    );

    let bindgen_var = format!(
        "BINDGEN_EXTRA_CLANG_ARGS_{}",
        build_env.target.rust_triple_underscored()
    );
    for warning in fold_ambient_flags(&mut env, &bindgen_var, |key| std::env::var(key).ok()) {
        eprintln!("warning: {warning}");
    }
    env
}

// User-supplied flags override defaults where order matters.
fn fold_ambient_flags(
    env: &mut BTreeMap<String, String>,
    bindgen_var: &str,
    ambient: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (key, plain) in [
        ("TARGET_CFLAGS", "CFLAGS"),
        ("TARGET_CXXFLAGS", "CXXFLAGS"),
        ("TARGET_CPPFLAGS", "CPPFLAGS"),
        (bindgen_var, "BINDGEN_EXTRA_CLANG_ARGS"),
    ] {
        let Some(tool) = env.get(key).cloned() else {
            continue;
        };
        match ambient(key).filter(|value| !value.is_empty()) {
            Some(value) => {
                let folded = if value.contains(&tool) {
                    value
                } else {
                    format!("{tool} {value}")
                };
                env.insert(key.to_owned(), folded);
            }
            None => {
                if ambient(plain).is_some_and(|value| !value.is_empty()) {
                    warnings.push(format!(
                        "${plain} is set, but `cargo ohos` sets ${key} and build scripts use \
                         the most specific variable only; put the flags in ${key} to compose"
                    ));
                }
            }
        }
    }
    warnings
}

fn contains_sequence(haystack: &[String], needle: &[String]) -> bool {
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

fn emit(build_env: &BuildEnv, format: Format) {
    let mut env = resolved_env(build_env);
    let mut warnings: Vec<String> = Vec::new();
    match format {
        Format::Json => {}
        Format::Sh | Format::Powershell => {
            env.remove("CARGO_ENCODED_RUSTFLAGS");
            env.retain(|key, _| {
                let mut chars = key.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            let flags = &build_env.flags.rustflags;
            if flags.iter().any(|f| f.contains(char::is_whitespace)) {
                warnings.push(
                    "A compiler flag contains whitespace, which `RUSTFLAGS` cannot represent. \
                     Use `--format json` and `CARGO_ENCODED_RUSTFLAGS` instead."
                        .to_owned(),
                );
            }
            env.insert("RUSTFLAGS".to_owned(), flags.join(" "));
        }
    }

    match format {
        Format::Json => {
            let value = serde_json::json!({
                "schema_version": 1,
                "cargo_ohos_version": env!("CARGO_PKG_VERSION"),
                "sdk": build_env.sdk,
                "target": build_env.target,
                "toolchain": build_env.toolchain,
                "flags": build_env.flags,
                "runtime_libraries": build_env.runtime_libraries,
                "env": env,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&value).expect("serializable")
            );
        }
        Format::Sh => {
            for warning in &warnings {
                eprintln!("# warning: {warning}");
            }
            for (key, value) in &env {
                println!("export {key}='{}'", value.replace('\'', r"'\''"));
            }
        }
        Format::Powershell => {
            for warning in &warnings {
                eprintln!("# warning: {warning}");
            }
            for (key, value) in &env {
                println!("$env:{key} = '{}'", value.replace('\'', "''"));
            }
        }
    }
}

fn spawn(build_env: Option<&BuildEnv>, argv: &[OsString]) -> Result<ExitCode, String> {
    let (program, args) = argv.split_first().ok_or("no command given")?;
    let mut cmd = Command::new(program);
    cmd.args(args);
    if let Some(build_env) = build_env {
        cmd.envs(passthrough_env(build_env));
        cmd.env_remove("RUSTFLAGS");
    }

    let status = cmd
        .status()
        .map_err(|e| format!("could not run `{}`: {e}", program.to_string_lossy()))?;
    Ok(match status.code() {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => ExitCode::from(code.min(255) as u8),
        None => ExitCode::FAILURE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_to_switch_to_the_installed_sdk() {
        let installed = Path::new("/cache/ohos-sdk/6.1/linux/23/native");

        let note = selection_note(installed, Some(installed));
        assert!(note.starts_with("cargo-ohos will pick this up"), "{note}");

        let note = selection_note(installed, Some(Path::new("/opt/sdk/native")));
        assert!(
            note.contains("currently selects the SDK at /opt/sdk/native"),
            "{note}"
        );
        assert!(note.contains("set OHOS_SDK_NATIVE"), "{note}");

        let note = selection_note(installed, None);
        assert!(note.contains("set OHOS_SDK_NATIVE"), "{note}");
    }

    #[test]
    fn parses_tool_version_output() {
        assert_eq!(parse_version("ohos-test-runner 0.1.5\n"), Some((0, 1, 5)));
        assert_eq!(
            parse_version("ohos-test-runner 1.2.3-rc.1"),
            Some((1, 2, 3))
        );
        assert_eq!(parse_version("ohos-test-runner 0.2"), Some((0, 2, 0)));
    }

    #[test]
    fn rejects_unparseable_version_output() {
        for text in [
            "",
            "Binary not found: --version",
            "tool 0.1.5.2",
            "tool next",
        ] {
            assert_eq!(parse_version(text), None, "text: {text}");
        }
    }

    #[test]
    fn orders_versions_against_the_requirement() {
        assert!(parse_version("t 0.1.4").unwrap() < REQUIRED_TEST_RUNNER_VERSION);
        assert!(parse_version("t 0.1.5").unwrap() >= REQUIRED_TEST_RUNNER_VERSION);
        assert!(parse_version("t 0.2.0").unwrap() >= REQUIRED_TEST_RUNNER_VERSION);
    }

    #[test]
    fn recognizes_only_our_own_configured_runner() {
        let runner = |value: &str| configured_test_runner(OsStr::new(value));

        assert_eq!(
            runner("/opt/bin/ohos-test-runner"),
            Some(PathBuf::from("/opt/bin/ohos-test-runner"))
        );
        // Cargo reads the variable as a command line.
        assert_eq!(
            runner("ohos-test-runner --flag"),
            Some(PathBuf::from("ohos-test-runner"))
        );
        assert_eq!(runner("qemu-aarch64"), None);
    }

    #[test]
    fn split_stops_at_double_dash() {
        let args: Vec<OsString> = [
            "test", "-t", "aarch64", "--", "--target", "foo", "--sdk", "x",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        let (options, rest) = split_cargo_args(args).unwrap();
        assert_eq!(options.target.as_deref(), Some("aarch64"));
        assert_eq!(
            rest,
            ["test", "--", "--target", "foo", "--sdk", "x"].map(OsString::from)
        );
    }

    #[test]
    fn manifest_path_is_taken_from_the_cargo_arguments() {
        let manifest_path =
            |args: &[&str]| manifest_path(&args.iter().map(OsString::from).collect::<Vec<_>>());

        assert_eq!(
            manifest_path(&["build", "--manifest-path", "a/Cargo.toml"]),
            Some(PathBuf::from("a/Cargo.toml"))
        );
        assert_eq!(
            manifest_path(&["build", "--manifest-path=a/Cargo.toml", "--release"]),
            Some(PathBuf::from("a/Cargo.toml"))
        );
        assert_eq!(manifest_path(&["build", "--release"]), None);
        // Behind the separator it belongs to the binary cargo runs.
        assert_eq!(
            manifest_path(&["run", "--", "--manifest-path", "a/Cargo.toml"]),
            None
        );
    }

    #[test]
    fn split_takes_llvm_and_inline_options() {
        let args: Vec<OsString> = ["build", "--llvm", "/toolchains/llvm", "--no-inline-flags"]
            .iter()
            .map(OsString::from)
            .collect();
        let (options, rest) = split_cargo_args(args).unwrap();
        assert_eq!(
            options.llvm.as_deref(),
            Some(std::path::Path::new("/toolchains/llvm"))
        );
        assert!(options.no_inline_flags);
        assert_eq!(rest, [OsString::from("build")]);
    }

    #[test]
    fn split_takes_the_emulator() {
        let (options, rest) =
            split_cargo_args(["test", "--emulator"].map(OsString::from).to_vec()).unwrap();
        assert_eq!(options.emulator, Some(None));
        assert_eq!(rest, [OsString::from("test")]);

        let args = ["test", "--emulator=arm", "--", "--emulator"].map(OsString::from);
        let (options, rest) = split_cargo_args(args.to_vec()).unwrap();
        assert_eq!(options.emulator, Some(Some("arm".to_owned())));
        assert_eq!(rest, ["test", "--", "--emulator"].map(OsString::from));
    }

    #[test]
    fn split_takes_min_api() {
        let args: Vec<OsString> = ["build", "--min-api", "14"].map(OsString::from).to_vec();
        let (options, rest) = split_cargo_args(args).unwrap();
        assert_eq!(options.min_api, Some(14));
        assert_eq!(rest, [OsString::from("build")]);

        let args: Vec<OsString> = ["build", "--min-api=21"].map(OsString::from).to_vec();
        let (options, _) = split_cargo_args(args).unwrap();
        assert_eq!(options.min_api, Some(21));

        let args: Vec<OsString> = ["build", "--min-api", "five"].map(OsString::from).to_vec();
        assert!(split_cargo_args(args).is_err());
    }

    #[test]
    fn min_api_gate() {
        let fake_sdk = |api_version: Option<u32>| sdk::Sdk {
            native_root: PathBuf::from("/sdk/native"),
            sysroot: PathBuf::from("/sdk/native/sysroot"),
            llvm_root: PathBuf::from("/sdk/native/llvm"),
            llvm_bin: PathBuf::from("/sdk/native/llvm/bin"),
            cmake: None,
            ninja: None,
            cmake_toolchain_file: None,
            api_version,
            version: None,
        };
        assert!(check_min_api(&fake_sdk(Some(21)), None).is_ok());
        assert!(check_min_api(&fake_sdk(Some(21)), Some(14)).is_ok());
        assert!(check_min_api(&fake_sdk(Some(14)), Some(14)).is_ok());
        assert!(check_min_api(&fake_sdk(Some(12)), Some(14)).is_err());
        assert!(check_min_api(&fake_sdk(None), Some(14)).is_err());
        assert!(check_min_api(&fake_sdk(None), None).is_ok());
    }

    #[test]
    fn split_takes_download_prebuilt() {
        let args: Vec<OsString> = ["build", "--download-prebuilt=19"]
            .iter()
            .map(OsString::from)
            .collect();
        let (options, rest) = split_cargo_args(args).unwrap();

        assert_eq!(options.download_prebuilt.as_deref(), Some("19"));
        assert_eq!(rest, [OsString::from("build")]);
    }

    #[test]
    fn explicit_toolchain_source_overrides_environment_default() {
        let (llvm, download) = resolve_toolchain_source(
            Some(PathBuf::from("explicit")),
            None,
            None,
            Some("19".to_owned()),
        )
        .unwrap();
        assert_eq!(llvm, Some(PathBuf::from("explicit")));
        assert_eq!(download, None);

        let (llvm, download) = resolve_toolchain_source(
            None,
            Some("19".to_owned()),
            Some(PathBuf::from("environment")),
            None,
        )
        .unwrap();
        assert_eq!(llvm, None);
        assert_eq!(download.as_deref(), Some("19"));
    }

    #[test]
    fn conflicting_environment_toolchain_sources_are_rejected() {
        assert!(resolve_toolchain_source(
            None,
            None,
            Some(PathBuf::from("environment")),
            Some("19".to_owned()),
        )
        .is_err());
    }

    #[test]
    fn fold_appends_ambient_after_tool_flags() {
        let mut env = BTreeMap::from([
            ("TARGET_CFLAGS".to_owned(), "--target=t".to_owned()),
            ("BINDGEN_EXTRA_CLANG_ARGS_x".to_owned(), "-Ii".to_owned()),
        ]);
        let warnings = fold_ambient_flags(&mut env, "BINDGEN_EXTRA_CLANG_ARGS_x", |key| {
            (key == "TARGET_CFLAGS").then(|| "-fsanitize=address".to_owned())
        });
        assert_eq!(env["TARGET_CFLAGS"], "--target=t -fsanitize=address");
        assert_eq!(env["BINDGEN_EXTRA_CLANG_ARGS_x"], "-Ii");
        assert!(warnings.is_empty());
    }

    #[test]
    fn fold_keeps_already_composed_ambient_values() {
        let mut env = BTreeMap::from([("TARGET_CFLAGS".to_owned(), "--target=t".to_owned())]);
        fold_ambient_flags(&mut env, "B", |key| {
            (key == "TARGET_CFLAGS").then(|| "--target=t -g".to_owned())
        });
        assert_eq!(env["TARGET_CFLAGS"], "--target=t -g");
    }

    #[test]
    fn fold_ignores_vars_the_tool_does_not_set() {
        let mut env = BTreeMap::new();
        let warnings = fold_ambient_flags(&mut env, "B", |key| {
            (key == "TARGET_CFLAGS").then(|| "-g".to_owned())
        });
        assert!(env.is_empty());
        assert!(warnings.is_empty());
    }

    #[test]
    fn fold_warns_about_masked_plain_vars() {
        let mut env = BTreeMap::from([
            ("TARGET_CFLAGS".to_owned(), "--target=t".to_owned()),
            ("BINDGEN_EXTRA_CLANG_ARGS_x".to_owned(), "-Ii".to_owned()),
        ]);
        let warnings = fold_ambient_flags(&mut env, "BINDGEN_EXTRA_CLANG_ARGS_x", |key| {
            matches!(key, "CFLAGS" | "BINDGEN_EXTRA_CLANG_ARGS").then(|| "-g".to_owned())
        });
        assert_eq!(env["TARGET_CFLAGS"], "--target=t");
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("$CFLAGS"));
        assert!(warnings[0].contains("$TARGET_CFLAGS"));
        assert!(warnings[1].contains("$BINDGEN_EXTRA_CLANG_ARGS "));
    }

    #[test]
    fn fold_does_not_warn_when_the_specific_var_is_also_ambient() {
        let mut env = BTreeMap::from([("TARGET_CFLAGS".to_owned(), "--target=t".to_owned())]);
        let warnings = fold_ambient_flags(&mut env, "B", |key| {
            matches!(key, "TARGET_CFLAGS" | "CFLAGS").then(|| "-g".to_owned())
        });
        assert!(warnings.is_empty());
    }

    #[test]
    fn sequence_containment() {
        let flags = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert!(contains_sequence(&flags("-a -b -c"), &flags("-b -c")));
        assert!(!contains_sequence(&flags("-a -b"), &flags("-b -c")));
        assert!(!contains_sequence(&flags("-b"), &flags("-b -c")));
        assert!(contains_sequence(&flags("-a"), &[]));
    }

    #[test]
    fn default_target_is_a_valid_target() {
        assert!(Target::parse(DEFAULT_TARGET).is_ok());
    }

    #[test]
    fn explicit_target_wins() {
        assert_eq!(resolve_target(Some("armv7".to_owned())), "armv7");
    }

    #[test]
    fn root_help_mentions_cargo_subcommands() {
        use clap::CommandFactory;
        let help = Cli::command().render_long_help().to_string();
        assert!(help.contains("cargo ohos build"));
        for name in CARGO_SUBCOMMANDS {
            assert!(help.contains(name), "help does not mention `{name}`");
        }
    }

    #[test]
    fn help_before_double_dash_is_a_help_request() {
        assert!(wants_cargo_help(&["build", "--help"].map(OsString::from)));
        assert!(wants_cargo_help(&["build", "-h"].map(OsString::from)));
        assert!(!wants_cargo_help(
            &["run", "--", "--help"].map(OsString::from)
        ));
        assert!(!wants_cargo_help(&["build"].map(OsString::from)));
    }

    #[test]
    fn target_help_still_needs_a_runner() {
        let args = ["run", "--", "--help"].map(OsString::from);
        assert!(runs_target_binaries("run", &args));
    }

    #[test]
    fn cargo_help_does_not_need_a_runner() {
        let args = ["run", "--help"].map(OsString::from);
        assert!(!runs_target_binaries("run", &args));
    }
}
