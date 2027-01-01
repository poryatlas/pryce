use std::process::{Command, Output};

fn pryce(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pryce"))
        .env_clear()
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
fn explicit_help_shows_available_options() {
    let help = pryce(&["--help"]);
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("--version")
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn bare_invocation_shows_help_without_linux_profile_management() {
    let bare = pryce(&[]);
    assert!(bare.status.success());
    assert!(bare.stderr.is_empty());
    assert_eq!(bare.stdout, pryce(&["--help"]).stdout);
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

#[cfg(target_os = "linux")]
mod linux {
    use super::{Command, Output, pryce};
    use std::{
        env, fs,
        os::unix::fs::symlink,
        path::{Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn help_documents_native_profile_commands() {
        let help = String::from_utf8(pryce(&["--help"]).stdout).unwrap();
        for option in [
            "init <profile> --host pi",
            "pryce show",
            "apply <profile> [--dry-run]",
            "clean <profile> [--dry-run]",
            "--no-input",
            "--starter",
            "--config-dir <path>",
            "--json",
            "--restore",
            "<tools_dir>/pi/current/bin/pi",
            "Run clean before",
        ] {
            assert!(help.contains(option), "missing help for {option}");
        }
    }

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = env::temp_dir()
                .canonicalize()
                .unwrap()
                .join(format!("pryce-cli-{}-{stamp}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn manage(home: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_pryce"))
            .env("HOME", home)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("PRYCE_CONFIG_DIR")
            .env_remove("PRYCE_DATA_DIR")
            .args(args)
            .output()
            .unwrap()
    }

    fn success(output: Output) -> Vec<u8> {
        assert!(output.status.success(), "{output:?}");
        output.stdout
    }

    #[test]
    fn same_named_launcher_resolves_to_os_selected_parent() {
        let fixture = Fixture::new();
        let a = fixture.0.join("a");
        let b = fixture.0.join("b");
        for home in [&a, &b] {
            success(manage(home, &["init", "pi-work", "--host", "pi"]));
            fs::write(home.join(".config/pryce/config.local.toml"),
                "data_dir = \"../../data\"\nbin_dir = \"../..\"\n[hosts.pi]\nexecutable = \"/usr/bin/printenv\"\n",
            ).unwrap();
            success(manage(home, &["apply", "pi-work"]));
        }
        fs::create_dir(b.join("child")).unwrap();
        symlink(b.join("child"), a.join("alias")).unwrap();

        let expected = format!("{}\n", b.join("data/roots/pi-work").display());
        for program in [
            a.join("alias/../pi-work"),
            PathBuf::from("./alias/../pi-work"),
        ] {
            let output = Command::new(program)
                .current_dir(&a)
                .env_remove("PATH")
                .arg("PI_CODING_AGENT_DIR")
                .output()
                .unwrap();
            assert_eq!(success(output), expected.as_bytes());
        }
        for dirs in [
            vec![a.join("alias/..")],
            vec![a.join("missing/.."), b.clone()],
        ] {
            let output = Command::new("pi-work")
                .current_dir(&a)
                .env("PATH", env::join_paths(dirs).unwrap())
                .arg("PI_CODING_AGENT_DIR")
                .output()
                .unwrap();
            assert_eq!(success(output), expected.as_bytes());
        }
    }

    #[test]
    fn management_rejects_parent_traversal_through_symlinks() {
        let fixture = Fixture::new();
        let home = fixture.0.join("home");
        success(manage(&home, &["init", "pi-work", "--host", "pi"]));
        let target = fixture.0.join("outside/child");
        fs::create_dir_all(&target).unwrap();
        symlink(target, home.join("alias")).unwrap();

        let local = home.join(".config/pryce/config.local.toml");
        for (key, toml) in [
            ("data_dir", "data_dir = \"~/alias/../data\""),
            ("tools_dir", "tools_dir = \"~/alias/../tools\""),
            ("bin_dir", "bin_dir = \"~/alias/../bin\""),
            ("executable", "[hosts.pi]\nexecutable = \"~/alias/../pi\""),
        ] {
            fs::write(&local, toml).unwrap();
            let output = manage(&home, &["apply", "pi-work"]);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(error.contains(key) && error.contains("symlink"), "{error}");
        }
        let config = home.join("alias/../config");
        let output = manage(
            &home,
            &[
                "init",
                "pi-work",
                "--host",
                "pi",
                "--config-dir",
                config.to_str().unwrap(),
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(!home.join("config").exists());
        assert!(!fixture.0.join("outside/config").exists());

        fs::write(
            &local,
            "tools_dir = \"../../tools\"\nbin_dir = \"../../bin\"",
        )
        .unwrap();
        let tools = home.join("tools/pi");
        fs::create_dir_all(tools.join("installed/bin")).unwrap();
        symlink("installed", tools.join("current")).unwrap();
        symlink("/usr/bin/printenv", tools.join("installed/bin/pi")).unwrap();
        success(manage(&home, &["apply", "pi-work", "--dry-run"]));
    }
}
