use std::{env, process::ExitCode};
#[cfg(target_os = "linux")]
use std::{ffi::OsStr, path::Path};

#[cfg(target_os = "linux")]
mod assets;
#[cfg(target_os = "linux")]
mod config;
#[cfg(target_os = "linux")]
mod fs;
#[cfg(target_os = "linux")]
mod pi;
#[cfg(target_os = "linux")]
mod profile;
#[cfg(target_os = "linux")]
mod project;
#[cfg(target_os = "linux")]
mod proxy;
#[cfg(target_os = "linux")]
mod report;
#[cfg(target_os = "linux")]
mod resolve;
#[cfg(target_os = "linux")]
mod tools;

#[cfg(target_os = "linux")]
type Result<T> = std::result::Result<T, String>;

#[cfg(target_os = "linux")]
const HELP: &str = "Pryce — configuration and assets for AI developer environments

Usage:
  pryce [show] [--json]
  pryce --help | --version
  pryce init <profile> --host pi [--no-input] [--starter]
  pryce show <profile> [--project <path>]
  pryce apply <profile> [--dry-run] [--project <path>] [--install]
  pryce apply <profile> --restore [--dry-run]
  pryce clean <profile> [--dry-run] [--project <path>]

On Linux and WSL2, pass --config-dir <path> before or after any command.
Use --json before or after any management command for a machine-readable result.
Use apply --install to provision a missing default Pi. To use an external Pi,
place it at <tools_dir>/pi/current/bin/pi or set [hosts.pi] executable in config.local.toml.
Run clean before changing published paths. Use apply --restore to recover a Profile.";

#[cfg(not(target_os = "linux"))]
const HELP: &str = "Pryce — configuration and assets for AI developer environments

Usage: pryce [--help | --version]

Profile management and launchers are available on Linux and WSL2.";

fn main() -> ExitCode {
    let mut args = env::args_os();
    let invoked = args.next().unwrap_or_else(|| "pryce".into());
    let args: Vec<_> = args.collect();

    #[cfg(not(target_os = "linux"))]
    drop(invoked);
    #[cfg(target_os = "linux")]
    if Path::new(&invoked).file_name() != Some(OsStr::new("pryce")) {
        return launch_result(profile::launch(Path::new(&invoked), args));
    }

    match args.as_slice() {
        #[cfg(not(target_os = "linux"))]
        [] => println!("{HELP}"),
        [flag] if flag == "--help" => println!("{HELP}"),
        [flag] if flag == "--version" => println!("pryce {}", env!("CARGO_PKG_VERSION")),
        _ => {
            #[cfg(target_os = "linux")]
            return manage(&args);
            #[cfg(not(target_os = "linux"))]
            {
                eprintln!(
                    "pryce: invalid arguments. Use a safe Profile name and the supported command options. Run 'pryce --help' for available options."
                );
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn launch_result(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pryce: {error}");
            ExitCode::from(1)
        }
    }
}

#[cfg(target_os = "linux")]
fn manage(args: &[std::ffi::OsString]) -> ExitCode {
    use config::Action;
    use report::Report;
    let (command, action, dry_run, json) = config::Command::parse(args);
    let Some(command) = command else {
        return Report::new(action, dry_run, json).invalid();
    };
    let name = &command.name;
    let mut report = Report::new(
        if name.is_empty() {
            "list"
        } else {
            command.action.label()
        },
        command.dry_run,
        json,
    );
    if !name.is_empty() {
        report.profile(name);
    }
    let result = if command.action == Action::Show {
        profile::diagnose(command, &mut report)
    } else {
        profile::manage(command, &mut report)
    };
    report.finish(result)
}

#[cfg(target_os = "linux")]
fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name != "pryce"
        && name.len() <= 240
        && bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
