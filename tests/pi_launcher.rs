#![cfg(target_os = "linux")]

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

#[path = "pi_launcher/m1_2.rs"]
mod m1_2;
#[path = "pi_launcher/m1_3.rs"]
mod m1_3;
#[path = "pi_launcher/m1_4_assets.rs"]
mod m1_4_assets;
#[path = "pi_launcher/m1_4_selection.rs"]
mod m1_4_selection;

const PRYCE: &str = env!("CARGO_BIN_EXE_pryce");
const PROFILE: &str = "pi-work";
const PROFILE_TOML: &str = "profiles/pi-work.toml";
const LOCATOR: &str = ".pi-work.pryce.json";
const SPEC: &str = "compiled/profiles/pi-work/launch.json";
const OWNER: &str = "profiles/pi-work/owner.json";
const ROOT: &str = "roots/pi-work";
const SELECTED_PI: &str = "pi/current/bin/pi";
const LOCAL_TOML: &str = concat!(
    "data_dir = '../state files'\n",
    "tools_dir = '../installed tools'\n",
    "bin_dir = '../launch bin'\n",
);
const FAKE_PI: &str = r#"#!/bin/sh
printf '%s\n' "$$"
printf '%s\000' "$0" "$(pwd -P)" "$PRYCE_PROFILE" "$PI_CODING_AGENT_DIR" "$HOME" \
    "$T3_MCP_TRANSPORT" "$HTTP_PROXY" "$https_proxy" "$NODE_USE_ENV_PROXY"
for arg do
    printf '%s\000' "$arg"
done
IFS= read -r input
printf '%s\n' "$input"
printf '%s\n' 'fake Pi stderr' >&2
exit 37
"#;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let temp_dir = fs::canonicalize(std::env::temp_dir()).unwrap();
        loop {
            let path = temp_dir.join(format!(
                "pryce-pi-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create sandbox {}: {error}", path.display()),
            }
        }
    }

    fn join(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn command(&self, executable: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(executable);
        command.env_clear().current_dir(&self.0);
        command
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    sandbox: Sandbox,
    config: PathBuf,
    data: PathBuf,
    tools: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let sandbox = Sandbox::new();
        let fixture = Self {
            config: sandbox.join("profile config"),
            data: sandbox.join("state files"),
            tools: sandbox.join("installed tools"),
            bin: sandbox.join("launch bin"),
            sandbox,
        };
        fixture.configured(LOCAL_TOML);
        fixture
    }

    fn configured(&self, local_toml: &str) {
        write(&self.config.join("config.local.toml"), local_toml);
    }

    fn manage(&self, args: &[&str]) -> Output {
        run(self
            .sandbox
            .command(PRYCE)
            .args(args)
            .arg("--config-dir")
            .arg(&self.config))
    }

    fn publish(&self) {
        self.install_pi();
        self.init();
        success(&self.manage(&["apply", PROFILE]));
    }

    fn install_pi(&self) -> PathBuf {
        let host = self.tools.join(SELECTED_PI);
        executable(&host, FAKE_PI);
        host
    }

    fn init(&self) {
        success(&self.manage(&["init", PROFILE, "--host", "pi", "--no-input"]));
    }

    fn entry(&self) -> PathBuf {
        self.bin.join(PROFILE)
    }
}

fn write(path: &Path, contents: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn executable(path: &Path, contents: &str) {
    write(path, contents);
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn run(command: &mut Command) -> Output {
    command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"))
}

fn success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

fn failure(output: &Output) {
    assert!(
        !output.status.success() && output.status.code().is_some(),
        "{output:?}"
    );
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).trim().is_empty(),
        "{output:?}"
    );
}

fn absent(path: &Path) {
    assert_eq!(
        fs::symlink_metadata(path).unwrap_err().kind(),
        io::ErrorKind::NotFound,
        "{}",
        path.display()
    );
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    mode: u32,
    inode: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    contents: Vec<u8>,
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Entry> {
    fn visit(root: &Path, path: &Path, entries: &mut BTreeMap<PathBuf, Entry>) {
        let metadata = fs::symlink_metadata(path).unwrap();
        let contents = if metadata.is_symlink() {
            fs::read_link(path).unwrap().into_os_string().into_vec()
        } else if metadata.is_file() {
            fs::read(path).unwrap()
        } else {
            for child in fs::read_dir(path).unwrap() {
                visit(root, &child.unwrap().path(), entries);
            }
            Vec::new()
        };
        entries.insert(
            path.strip_prefix(root).unwrap().to_owned(),
            Entry {
                mode: metadata.mode(),
                inode: metadata.ino(),
                modified: (metadata.mtime(), metadata.mtime_nsec()),
                changed: (metadata.ctime(), metadata.ctime_nsec()),
                contents,
            },
        );
    }

    let mut entries = BTreeMap::new();
    visit(root, root, &mut entries);
    entries
}

// Inspect the small public records without requiring a JSON dependency in the test crate.
fn json_scalar<'a>(document: &'a str, field: &str, expected: &str) -> &'a str {
    let key = format!("\"{field}\"");
    let (_, rest) = document
        .split_once(&key)
        .unwrap_or_else(|| panic!("missing {key}: {document}"));
    let value = rest.trim_start().strip_prefix(':').unwrap().trim_start();
    let end = value
        .strip_prefix(expected)
        .unwrap_or_else(|| panic!("expected {key} = {expected}: {document}"));
    assert!(end.trim_start().starts_with([',', '}']), "{document}");
    value
}

fn file_receipt(path: &Path) -> Value {
    let metadata = fs::symlink_metadata(path).unwrap();
    json!({"device": metadata.dev(), "inode": metadata.ino()})
}

fn v1_owner(fixture: &Fixture) -> Value {
    // These fixtures have no compiled assets. The spec, locator, and project
    // receipts retain their v1 layout even when a new apply writes a v2 owner.
    let spec: Value = serde_json::from_slice(&fs::read(fixture.data.join(SPEC)).unwrap()).unwrap();
    assert_eq!(spec["version"], 1);
    assert!(spec["plan"].get("assets").is_none());
    json!({
        "version": 1,
        "host": "pi",
        "profile": PROFILE,
        "config_dir": spec["config_dir"],
        "state": "published",
        "expected": spec,
        "root_id": file_receipt(&fixture.data.join(ROOT)),
        "outputs": {
            "spec": file_receipt(&fixture.data.join(SPEC)),
            "launcher": file_receipt(&fixture.entry()),
            "locator": file_receipt(&fixture.bin.join(LOCATOR)),
        },
        "publication": "1-1",
    })
}

fn mark_v1_publishing(fixture: &Fixture) -> String {
    let mut owner = v1_owner(fixture);
    owner["state"] = json!("publishing");
    let record = serde_json::to_string_pretty(&owner).unwrap();
    write(&fixture.data.join(OWNER), &record);
    record
}

fn native_state(data: &Path) -> PathBuf {
    let root = data.join(ROOT);
    write(&root.join("auth.json"), r#"{"fake":"login"}"#);
    write(&root.join("settings.json"), r#"{"theme":"dark"}"#);
    write(&root.join("sessions/session.jsonl"), "fixture history\n");
    root
}

fn json_report(output: &Output, command: &str, status: i32, dry_run: bool) -> Value {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("expected one JSON report: {error}: {output:?}"));
    assert_eq!(report["schema_version"], 1, "{report}");
    assert_eq!(
        report["pryce_version"],
        env!("CARGO_PKG_VERSION"),
        "{report}"
    );
    assert_eq!(report["command"], command, "{report}");
    assert_eq!(report["dry_run"], dry_run, "{report}");
    assert_eq!(report["ok"], status == 0, "{report}");
    assert!(report["profiles"].is_array(), "{report}");
    let issues = report["issues"].as_array().unwrap();
    assert!(status == 0 || !issues.is_empty(), "{report}");
    for issue in issues {
        for field in ["code", "severity", "remedy"] {
            assert!(
                issue[field]
                    .as_str()
                    .is_some_and(|text| !text.trim().is_empty()),
                "missing {field}: {issue}"
            );
        }
    }
    report
}

#[test]
fn custom_paths_preview_and_idempotent_publication() {
    let fixture = Fixture::new();
    let host = fixture.install_pi();
    success(&run(fixture
        .sandbox
        .command(PRYCE)
        .arg("--config-dir")
        .arg(&fixture.config)
        .args(["init", PROFILE, "--host", "pi"])));
    let profile = fixture.config.join(PROFILE_TOML);
    let source = fs::read_to_string(&profile).unwrap() + "\n# Local annotation\n";
    write(&profile, &source);
    let sources_before = snapshot(&fixture.config);
    fixture.init();
    assert_eq!(snapshot(&fixture.config), sources_before);

    let before = snapshot(&fixture.sandbox.0);
    success(&fixture.manage(&["show", PROFILE]));
    success(&fixture.manage(&["apply", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);
    success(&fixture.manage(&["apply", PROFILE]));

    assert_eq!(
        fs::canonicalize(fixture.entry()).unwrap(),
        fs::canonicalize(PRYCE).unwrap()
    );
    assert!(fs::symlink_metadata(fixture.entry()).unwrap().is_symlink());
    let spec = fixture.data.join(SPEC);
    assert!(spec.is_file());
    let locator = fs::read_to_string(fixture.bin.join(LOCATOR)).unwrap();
    json_scalar(&locator, "version", "1");
    json_scalar(&locator, "profile", "\"pi-work\"");
    json_scalar(&locator, "spec", &format!("{:?}", spec.to_str().unwrap()));
    let owner = fixture.data.join(OWNER);
    json_scalar(
        &fs::read_to_string(&owner).unwrap(),
        "state",
        "\"published\"",
    );

    let root = native_state(&fixture.data);
    let before = snapshot(&fixture.sandbox.0);
    success(&fixture.manage(&["apply", PROFILE]));
    success(&fixture.manage(&["clean", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);

    let native_before = snapshot(&root);
    let sources_before = snapshot(&fixture.config);
    let host_before = fs::read(&host).unwrap();
    success(&fixture.manage(&["clean", PROFILE]));
    success(&fixture.manage(&["clean", PROFILE]));
    for path in [fixture.entry(), fixture.bin.join(LOCATOR), spec] {
        absent(&path);
    }
    json_scalar(&fs::read_to_string(owner).unwrap(), "state", "\"idle\"");
    assert_eq!(snapshot(&root), native_before);
    assert_eq!(snapshot(&fixture.config), sources_before);
    assert_eq!(fs::read(host).unwrap(), host_before);
}

fn handoff(command: &mut Command, args: &[OsString]) -> Output {
    let mut child = command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    let mut stdin = child.stdin.take().unwrap();
    // A pre-handoff failure can close the input pipe before the parent writes to it.
    if let Err(error) = stdin.write_all(b"  rpc request \\ with spaces  \n") {
        assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    }
    drop(stdin);
    let pid = child.id();
    let mut output = child.wait_with_output().unwrap();
    let prefix = format!("{pid}\n");
    assert!(output.stdout.starts_with(prefix.as_bytes()), "{output:?}");
    output.stdout.drain(..prefix.len());
    output
}

#[test]
fn name_and_absolute_launch_preserve_the_native_process_interface() {
    let fixture = Fixture::new();
    let host = fixture.install_pi();
    fixture.init();
    success(&fixture.manage(&["apply", PROFILE]));
    let home = fixture.sandbox.join("caller home");
    let cwd = fixture.sandbox.join("caller project");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&cwd).unwrap();
    let args = [
        OsString::from("--version"),
        OsString::from("with spaces; $literal"),
        OsString::from(""),
        OsString::from("路径"),
        OsString::from_vec(b"non-UTF8-\xff".to_vec()),
    ];
    let caller = |executable: &OsStr| {
        let mut command = fixture.sandbox.command(executable);
        command
            .current_dir(&cwd)
            .env("HOME", &home)
            .env("T3_MCP_TRANSPORT", "stdio")
            .env("HTTP_PROXY", "http://proxy.example:8080")
            .env("https_proxy", "http://proxy.example:8081")
            .env("NODE_USE_ENV_PROXY", "1");
        command
    };
    let expected = handoff(
        caller(host.as_os_str())
            .env("PRYCE_PROFILE", PROFILE)
            .env("PI_CODING_AGENT_DIR", fixture.data.join(ROOT)),
        &args,
    );
    assert_eq!(expected.status.code(), Some(37));
    assert!(
        expected
            .stdout
            .ends_with(b"  rpc request \\ with spaces  \n")
    );
    assert_eq!(expected.stderr, b"fake Pi stderr\n");

    let assert_handoff = |command: &mut Command| {
        let output = handoff(command, &args);
        assert_eq!(output.status, expected.status);
        assert_eq!(output.stdout, expected.stdout);
        assert_eq!(output.stderr, expected.stderr);
    };
    assert_handoff(&mut caller(fixture.entry().as_os_str()));

    for source in ["config.toml", "config.local.toml", PROFILE_TOML] {
        let path = fixture.config.join(source);
        if path.exists() {
            fs::rename(&path, path.with_extension("archived")).unwrap();
        }
    }
    assert_handoff(caller(OsStr::new(PROFILE)).env("PATH", &fixture.bin));
    assert_handoff(
        caller(OsStr::new(PROFILE))
            .env("PATH", &fixture.bin)
            .env("PRYCE_CONFIG_DIR", fixture.sandbox.join("unrelated config"))
            .env("PRYCE_DATA_DIR", fixture.sandbox.join("unrelated data"))
            .env("XDG_CONFIG_HOME", fixture.sandbox.join("unrelated xdg"))
            .env("PRYCE_PROFILE", "wrong-profile")
            .env("PI_CODING_AGENT_DIR", fixture.sandbox.join("wrong root")),
    );
}

#[test]
fn management_resolves_home_xdg_and_explicit_overrides_in_order() {
    for mode in ["home", "xdg", "env"] {
        let sandbox = Sandbox::new();
        let home = sandbox.join("home");
        fs::create_dir(&home).unwrap();
        let xdg_config = sandbox.join("xdg config");
        let xdg_data = sandbox.join("xdg data");
        let (config, data) = match mode {
            "home" => (home.join(".config/pryce"), home.join(".local/share/pryce")),
            "xdg" => (xdg_config.join("pryce"), xdg_data.join("pryce")),
            _ => (
                sandbox.join("environment config"),
                sandbox.join("environment data"),
            ),
        };
        let management = || {
            let mut command = sandbox.command(PRYCE);
            command.env("HOME", &home);
            if mode != "home" {
                command
                    .env("XDG_CONFIG_HOME", &xdg_config)
                    .env("XDG_DATA_HOME", &xdg_data);
            }
            if mode == "env" {
                command
                    .env("PRYCE_CONFIG_DIR", &config)
                    .env("PRYCE_DATA_DIR", &data);
            }
            command
        };
        success(&run(management().args([
            "init",
            PROFILE,
            "--host",
            "pi",
            "--no-input",
        ])));
        assert!(config.join(PROFILE_TOML).is_file(), "{mode}");
        if mode == "env" {
            write(
                &config.join("config.local.toml"),
                "data_dir = '../ignored data'\n",
            );
            success(&run(management()
                .args([
                    "init",
                    PROFILE,
                    "--host",
                    "pi",
                    "--no-input",
                    "--config-dir",
                ])
                .arg(sandbox.join("flag config"))));
            assert!(sandbox.join("flag config").join(PROFILE_TOML).is_file());
        }
        executable(&data.join("tools").join(SELECTED_PI), "#!/bin/sh\nexit 0\n");
        success(&run(management().args(["apply", PROFILE])));
        assert!(data.join(SPEC).is_file(), "{mode}");
        success(&run(
            &mut sandbox.command(home.join(".local/bin").join(PROFILE))
        ));
        if mode == "env" {
            absent(&sandbox.join("ignored data"));
            absent(&xdg_config.join("pryce"));
        }
    }
}

#[test]
fn relative_management_environment_paths_are_based_on_the_callers_directory() {
    let sandbox = Sandbox::new();
    let cwd = sandbox.join("caller");
    let config = cwd.join("cfg");
    let data = cwd.join("data");
    let bin = config.join("launchers");
    write(&config.join(PROFILE_TOML), "host = 'pi'\n");
    write(
        &config.join("config.local.toml"),
        "data_dir = './fallback-data'\ntools_dir = './tools'\nbin_dir = './launchers'\n",
    );
    executable(
        &config.join("tools").join(SELECTED_PI),
        "#!/bin/sh\nexit 0\n",
    );
    let manage = |operation| {
        run(sandbox
            .command(PRYCE)
            .current_dir(&cwd)
            .env("PRYCE_CONFIG_DIR", "./cfg")
            .env("PRYCE_DATA_DIR", "./data")
            .args([operation, PROFILE]))
    };
    success(&manage("show"));
    success(&manage("apply"));
    let published = manage("show");
    success(&published);
    assert!(
        String::from_utf8_lossy(&published.stdout)
            .lines()
            .any(|line| line == "Applied: current"),
        "{published:?}"
    );
    assert!(data.join(SPEC).is_file());
    assert!(bin.join(LOCATOR).is_file());
    success(&run(&mut sandbox.command(bin.join(PROFILE))));
    success(&manage("clean"));
    for path in [
        bin.join(PROFILE),
        bin.join(LOCATOR),
        data.join(SPEC),
        config.join("data"),
        config.join("fallback-data"),
        sandbox.join("data"),
    ] {
        absent(&path);
    }
    assert!(data.join(OWNER).is_file());
}

#[test]
fn host_override_wins_and_neither_invalid_override_nor_path_falls_back() {
    let fixture = Fixture::new();
    fixture.init();
    let selected = fixture.install_pi();
    let override_pi = fixture.sandbox.join("external Pi");
    let config = |host: &Path| {
        format!(
            "{LOCAL_TOML}[hosts.pi]\nexecutable = {:?}\n",
            host.to_str().unwrap()
        )
    };
    fixture.configured(&config(&override_pi));
    failure(&fixture.manage(&["apply", PROFILE]));
    absent(&fixture.entry());

    executable(&override_pi, "#!/bin/sh\nprintf 'external Pi\\n'\n");
    success(&fixture.manage(&["apply", PROFILE]));
    let output = run(&mut fixture.sandbox.command(fixture.entry()));
    success(&output);
    assert_eq!(output.stdout, b"external Pi\n");

    fixture.configured(LOCAL_TOML);
    let before = snapshot(&fixture.sandbox.0);
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);
    success(&fixture.manage(&["clean", PROFILE]));
    success(&fixture.manage(&["apply", PROFILE]));
    fs::remove_file(&selected).unwrap();
    let decoy = fixture.sandbox.join("path decoy");
    executable(&decoy.join("pi"), "#!/bin/sh\nprintf 'unexpected Pi\\n'\n");
    failure(&run(fixture
        .sandbox
        .command(fixture.entry())
        .env("PATH", &decoy)));
    success(&fixture.manage(&["clean", PROFILE]));
    failure(&run(fixture
        .sandbox
        .command(PRYCE)
        .env("PATH", &decoy)
        .args(["apply", PROFILE, "--config-dir"])
        .arg(&fixture.config)));
    absent(&fixture.entry());
}

#[test]
fn launch_rejects_missing_locator_wrong_owner_and_an_impersonating_entry() {
    let fixture = Fixture::new();
    fixture.publish();
    let locator = fixture.bin.join(LOCATOR);
    let saved_locator = fixture.sandbox.join("saved locator");
    fs::rename(&locator, &saved_locator).unwrap();
    failure(&run(&mut fixture.sandbox.command(fixture.entry())));
    fs::rename(&saved_locator, &locator).unwrap();

    let impostor = fixture.sandbox.join("impostor bin");
    fs::create_dir(&impostor).unwrap();
    symlink(PRYCE, impostor.join(PROFILE)).unwrap();
    fs::copy(&locator, impostor.join(LOCATOR)).unwrap();
    failure(&run(&mut fixture.sandbox.command(impostor.join(PROFILE))));

    let other = Fixture::new();
    other.publish();
    fs::copy(other.data.join(OWNER), fixture.data.join(OWNER)).unwrap();
    failure(&run(&mut fixture.sandbox.command(fixture.entry())));
}

#[test]
fn interrupted_publication_requires_clean_and_preserves_native_state() {
    for missing_count in 1..=3 {
        let fixture = Fixture::new();
        fixture.publish();
        let root = native_state(&fixture.data);
        let native_before = snapshot(&root);
        let owner = fixture.data.join(OWNER);
        let interrupted = mark_v1_publishing(&fixture);
        if missing_count == 1 {
            failure(&run(&mut fixture.sandbox.command(fixture.entry())));
        }

        let artifacts = [
            fixture.bin.join(LOCATOR),
            fixture.entry(),
            fixture.data.join(SPEC),
        ];
        for path in &artifacts[..missing_count] {
            fs::remove_file(path).unwrap();
        }
        failure(&fixture.manage(&["apply", PROFILE]));
        assert_eq!(fs::read_to_string(&owner).unwrap(), interrupted);
        for path in &artifacts[..missing_count] {
            absent(path);
        }
        let before = snapshot(&fixture.sandbox.0);
        for args in [
            &["apply", PROFILE, "--restore", "--dry-run"][..],
            &["apply", PROFILE, "--restore"][..],
        ] {
            let output = fixture.manage(args);
            failure(&output);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("clean"));
            assert_eq!(snapshot(&fixture.sandbox.0), before);
        }
        for _ in 0..2 {
            success(&fixture.manage(&["clean", PROFILE]));
            for path in &artifacts {
                absent(path);
            }
            json_scalar(&fs::read_to_string(&owner).unwrap(), "state", "\"idle\"");
            assert_eq!(snapshot(&root), native_before);
        }
        success(&fixture.manage(&["apply", PROFILE]));
        assert_eq!(snapshot(&root), native_before);
    }
}

#[test]
fn failed_first_publication_does_not_reserve_an_unpublished_native_root() {
    let fixture = Fixture::new();
    fixture.init();
    fixture.install_pi();
    // A missing parent lets preflight finish. Creating the long component then fails during staging.
    let parent = fixture.sandbox.join("publication parent");
    let long_component = "x".repeat(300);
    fixture.configured(&LOCAL_TOML.replace(
        "launch bin",
        &format!("publication parent/{long_component}"),
    ));
    failure(&fixture.manage(&["apply", PROFILE]));

    let owner = fixture.data.join(OWNER);
    let root = fixture.data.join(ROOT);
    json_scalar(&fs::read_to_string(&owner).unwrap(), "root_id", "null");
    absent(&root);
    absent(&fixture.data.join(SPEC));
    if parent.exists() {
        fs::remove_dir(&parent).unwrap();
    }
    success(&fixture.manage(&["clean", PROFILE]));
    let idle = fs::read_to_string(&owner).unwrap();
    json_scalar(&idle, "state", "\"idle\"");
    json_scalar(&idle, "root_id", "null");

    fixture.configured(LOCAL_TOML);
    let root = native_state(&fixture.data);
    let before = snapshot(&root);
    let output = fixture.manage(&["apply", PROFILE]);
    failure(&output);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(snapshot(&root), before);
    assert_eq!(fs::read_to_string(owner).unwrap(), idle);
    absent(&fixture.entry());
    absent(&fixture.bin.join(LOCATOR));
    absent(&fixture.data.join(SPEC));
}

#[test]
fn show_reports_config_publication_and_pi_readiness_without_writing() {
    let fixture = Fixture::new();
    fixture.init();
    let show = |code| {
        let before = snapshot(&fixture.sandbox.0);
        let output = fixture.manage(&["show", PROFILE]);
        assert_eq!(snapshot(&fixture.sandbox.0), before);
        assert_eq!(output.status.code(), Some(code), "{output:?}");
        if code == 0 {
            assert!(output.stderr.is_empty(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        } else {
            failure(&output);
            String::from_utf8(output.stderr).unwrap()
        }
    };
    let expect = |code, applied, pi| {
        let report = show(code);
        for field in [
            "Config: valid".to_owned(),
            format!("Applied: {applied}"),
            format!("Pi: {pi}"),
        ] {
            assert!(report.lines().any(|line| line == field), "{report}");
        }
    };
    expect(1, "missing", "unavailable");
    let host = fixture.install_pi();
    expect(0, "missing", "ready");
    success(&fixture.manage(&["apply", PROFILE]));
    expect(0, "current", "ready");
    let moved_host = host.with_extension("moved");
    fs::rename(&host, &moved_host).unwrap();
    expect(1, "current", "unavailable");
    fs::rename(moved_host, host).unwrap();

    fixture.configured(&LOCAL_TOML.replace("launch bin", "changed bin"));
    expect(1, "outdated", "ready");
    fixture.configured(LOCAL_TOML);
    let profile = fixture.config.join(PROFILE_TOML);
    write(&profile, "host = [\n");
    let invalid = show(1);
    assert!(
        !invalid.contains("Config: valid") && !invalid.contains("Applied: current"),
        "{invalid}"
    );
    write(&profile, "host = 'pi'\n");

    let locator = fixture.bin.join(LOCATOR);
    let original = fixture.sandbox.join("original locator");
    fs::rename(&locator, &original).unwrap();
    write(&locator, "user replacement\n");
    expect(1, "unknown", "ready");
    fs::rename(original, locator).unwrap();
    mark_v1_publishing(&fixture);
    expect(1, "unknown", "ready");
}

#[test]
fn ownership_refuses_unregistered_artifacts_and_foreign_config_even_after_clean() {
    let fixture = Fixture::new();
    fixture.install_pi();
    fixture.init();
    let root = native_state(&fixture.data);
    let native_before = snapshot(&root);
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(snapshot(&root), native_before);
    absent(&fixture.data.join(OWNER));
    absent(&fixture.entry());
    fs::remove_dir_all(&root).unwrap();

    let target = fixture.sandbox.join("user tool");
    write(&target, "user-owned tool\n");
    fs::create_dir_all(&fixture.bin).unwrap();
    symlink(&target, fixture.entry()).unwrap();
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(fs::read_link(fixture.entry()).unwrap(), target);
    assert_eq!(fs::read_to_string(&target).unwrap(), "user-owned tool\n");
    fs::remove_file(fixture.entry()).unwrap();

    let unregistered_spec = fixture.data.join(SPEC);
    write(&unregistered_spec, "unregistered launch spec\n");
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(
        fs::read_to_string(&unregistered_spec).unwrap(),
        "unregistered launch spec\n"
    );
    fs::remove_file(unregistered_spec).unwrap();

    success(&fixture.manage(&["apply", PROFILE]));
    let root = native_state(&fixture.data);
    let native_before = snapshot(&root);
    let foreign_config = fixture.sandbox.join("other config");
    write(&foreign_config.join(PROFILE_TOML), "host = 'pi'\n");
    write(
        &foreign_config.join("config.local.toml"),
        LOCAL_TOML.replace("launch bin", "other bin"),
    );
    let foreign = |operation: &str| {
        run(fixture
            .sandbox
            .command(PRYCE)
            .args([operation, PROFILE, "--config-dir"])
            .arg(&foreign_config))
    };
    let published = snapshot(&fixture.sandbox.0);
    failure(&foreign("apply"));
    failure(&foreign("clean"));
    assert_eq!(snapshot(&fixture.sandbox.0), published);
    success(&fixture.manage(&["clean", PROFILE]));
    failure(&foreign("apply"));
    absent(&fixture.sandbox.join("other bin").join(PROFILE));
    assert_eq!(snapshot(&root), native_before);
    assert!(fixture.data.join(OWNER).is_file());
}

#[test]
fn clean_preserves_user_replacements_and_their_symlink_targets() {
    let fixture = Fixture::new();
    fixture.publish();
    let root = native_state(&fixture.data);
    let native_before = snapshot(&root);
    let target = fixture.sandbox.join("replacement target");
    write(&target, "user data\n");
    let spec = fixture.data.join(SPEC);
    fs::remove_file(fixture.entry()).unwrap();
    fs::remove_file(&spec).unwrap();
    symlink(&target, fixture.entry()).unwrap();
    symlink(&target, &spec).unwrap();

    let assert_conflicts = |output: Output| {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let diagnostic = String::from_utf8_lossy(&output.stderr).to_lowercase();
        for object in ["launcher", "launch spec"] {
            assert!(diagnostic.contains(object), "{output:?}");
        }
    };
    let before = snapshot(&fixture.sandbox.0);
    assert_conflicts(fixture.manage(&["clean", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);

    assert_conflicts(fixture.manage(&["clean", PROFILE]));
    for path in [fixture.entry(), spec] {
        assert_eq!(fs::read_link(path).unwrap(), target);
    }
    absent(&fixture.bin.join(LOCATOR));
    assert_eq!(fs::read_to_string(&target).unwrap(), "user data\n");
    assert_eq!(snapshot(&root), native_before);
    assert!(fixture.data.join(OWNER).is_file());
}

const PRIVATE_FIXTURE_VALUE: &str = "synthetic-private-value-for-pryce-tests";

#[test]
fn unsupported_toml_is_rejected_without_writes_or_input_echo() {
    for (path, section, field) in [
        ("config.toml", "[common]\n", "unknown_setting"),
        (
            "profiles/pi-work.local.toml",
            "[settings]\n",
            "unknown_setting",
        ),
        ("config.local.toml", "", "extra_field"),
        (
            "config.local.toml",
            "[accounts.fixture]\n",
            "unknown_binding",
        ),
        ("config.local.toml", "[env]\n", "OPENAI_API_KEY"),
        ("config.local.toml", "[proxies.fixture]\n", "endpoint"),
        ("config.local.toml", "[hosts.omp]\n", "executable"),
        (PROFILE_TOML, "", "host"),
        (PROFILE_TOML, "host = 'pi'\n", "extra_field"),
    ] {
        let fixture = Fixture::new();
        fixture.init();
        fixture.install_pi();
        let prefix = if path == "config.local.toml" {
            LOCAL_TOML
        } else {
            ""
        };
        write(
            &fixture.config.join(path),
            format!("{prefix}{section}{field} = '{PRIVATE_FIXTURE_VALUE}'\n"),
        );
        let before = snapshot(&fixture.sandbox.0);
        for operation in ["show", "apply"] {
            let output = fixture.manage(&[operation, PROFILE]);
            failure(&output);
            assert_eq!(
                output.status.code(),
                Some(1),
                "{operation} {path} {section:?} {field}: {output:?}"
            );
            assert!(
                !String::from_utf8_lossy(&output.stderr).contains(PRIVATE_FIXTURE_VALUE),
                "{output:?}"
            );
            assert_eq!(
                snapshot(&fixture.sandbox.0),
                before,
                "{operation} {path} {section:?} {field}"
            );
        }
    }
}

#[test]
fn cli_misuse_exits_two_before_writing() {
    let fixture = Fixture::new();
    let before = snapshot(&fixture.sandbox.0);
    for args in [
        &["apply"][..],
        &["show", PROFILE, "--dry-run"],
        &["clean", PROFILE, "--unknown"],
        &["init", PROFILE, "--host"],
        &["init", PROFILE, "--host", "omp"],
        &["init", PROFILE, "--host", PRIVATE_FIXTURE_VALUE],
        &["show", PROFILE, "--install"],
        &["apply", PROFILE, "--install", "--install"],
        &["init", PROFILE, "--host", "pi", "--starter", "--starter"],
        &["show", PROFILE, "--starter"],
        &["apply", PROFILE, "--starter"],
        &["clean", PROFILE, "--starter"],
        &["show", PROFILE, "--restore"],
        &["apply", PROFILE, "--restore", "--restore"],
        &["apply", PROFILE, "--restore", "--install"],
        &[
            "apply",
            PROFILE,
            "--restore",
            "--project",
            PRIVATE_FIXTURE_VALUE,
        ],
        &["show", PROFILE, "--project"],
        &[
            "init",
            PROFILE,
            "--host",
            "pi",
            "--project",
            PRIVATE_FIXTURE_VALUE,
        ],
        &["show", "--project", PRIVATE_FIXTURE_VALUE],
        &["apply", "--restore"],
        &["init", "--host", "pi"],
        &["clean"],
    ] {
        let result = fixture.manage(args);
        failure(&result);
        assert_eq!(result.status.code(), Some(2), "{args:?}: {result:?}");
        assert!(
            !String::from_utf8_lossy(&result.stderr).contains(PRIVATE_FIXTURE_VALUE),
            "{result:?}"
        );
    }
    assert_eq!(snapshot(&fixture.sandbox.0), before);
}
