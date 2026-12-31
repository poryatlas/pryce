use std::process::{Command, Output};

fn pryce(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pryce"))
        .args(args)
        .output()
        .expect("run pryce")
}

#[test]
fn version_matches_package() {
    let output = pryce(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        concat!("pryce ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn bare_invocation_shows_available_options() {
    let help = pryce(&["--help"]);
    let bare = pryce(&[]);
    assert!(help.status.success() && bare.status.success());
    assert!(help.stderr.is_empty() && bare.stderr.is_empty());
    assert_eq!(bare.stdout, help.stdout);
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("--version")
    );
}

#[test]
fn unsupported_arguments_fail_without_echoing_input() {
    for args in [
        &["--unknown"][..],
        &["--version", "private-value"],
        &["--help", "extra"],
    ] {
        let output = pryce(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("pryce --help"));
        assert!(!error.contains(args.last().unwrap()));
    }
}
