use std::{env, process::ExitCode};

const HELP: &str = "Pryce — configuration and assets for AI developer environments

Usage: pryce [--help | --version]

This development build has no Profile management or host launch support yet.";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, None) => println!("{HELP}"),
        (Some(flag), None) if flag == "--help" => println!("{HELP}"),
        (Some(flag), None) if flag == "--version" => {
            println!("pryce {}", env!("CARGO_PKG_VERSION"))
        }
        _ => {
            eprintln!("pryce: unsupported arguments. Run 'pryce --help' for available options.");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
