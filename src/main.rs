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
mod resolve;
#[cfg(target_os = "linux")]
mod tools;

#[cfg(target_os = "linux")]
type Result<T> = std::result::Result<T, String>;

#[cfg(target_os = "linux")]
const HELP: &str = "Pryce — configuration and assets for AI developer environments

Usage:
  pryce [--help | --version]
  pryce init <profile> --host pi [--no-input] [--starter]
  pryce show <profile> [--project <path>]
  pryce apply <profile> [--dry-run] [--project <path>] [--install]
  pryce clean <profile> [--dry-run] [--project <path>]

On Linux and WSL2, pass --config-dir <path> before or after any command.
Use apply --install to provision a missing default Pi. To use an external Pi,
place it at <tools_dir>/pi/current/bin/pi or set [hosts.pi] executable in config.local.toml.
Run clean before changing published paths or recovering an interrupted publication.";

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
        return report(profile::launch(Path::new(&invoked), args));
    }

    match args.as_slice() {
        [] => println!("{HELP}"),
        [flag] if flag == "--help" => println!("{HELP}"),
        [flag] if flag == "--version" => println!("pryce {}", env!("CARGO_PKG_VERSION")),
        _ => {
            #[cfg(target_os = "linux")]
            if let Some(command) = config::Command::parse(&args) {
                return report(profile::manage(command));
            }
            eprintln!(
                "pryce: invalid arguments. Use a safe Profile name and the supported command options. Run 'pryce --help' for available options."
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn report(result: Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pryce: {error}");
            ExitCode::from(1)
        }
    }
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
