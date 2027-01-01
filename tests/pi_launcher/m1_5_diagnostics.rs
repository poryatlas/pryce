use super::*;
use crate::m1_2::{literal_shell_words, overlay};

const HOST_OUTPUT: &str = "fixture-private-host-output";
const HELPER_ARG: &str = "fixture-private-helper-arg";
const ENV_VALUE: &str = "fixture-private-env-value";
const AUTH_VALUE: &str = "fixture-private-native-auth";
const ENDPOINT: &str = "http://127.0.0.1:9/private-model-endpoint";

fn profile(report: &Value, name: &str) -> Value {
    let profiles = report["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 1, "{report}");
    assert_eq!(profiles[0]["name"], name, "{report}");
    profiles[0].clone()
}

fn privacy_fixture(f: &Fixture, url: &str) -> (PathBuf, PathBuf) {
    let marker = f.sandbox.join("command executed");
    for path in [
        f.tools.join(SELECTED_PI),
        f.sandbox.join("fixture commands/npm"),
        f.sandbox.join("helper"),
    ] {
        executable(
            &path,
            &format!(
                "#!/bin/sh\n: > \"{}\"\nprintf '%s\\n' '{HOST_OUTPUT}'\n",
                marker.display()
            ),
        );
    }
    let helper = f.sandbox.join("helper");
    f.configured(&format!(
        "{LOCAL_TOML}
[common]
proxy = 'route'
[env]
EDITOR = '{ENV_VALUE}'
[proxies.route]
candidates = [{url:?}]
resolve_cmd = [{helper:?}, '{HELPER_ARG}']
[models.fixture]
id = 'fixture-model'
account = 'fixture'
[accounts.fixture]
provider = 'fixture-gateway'
mode = 'secret'
protocol = 'openai-completions'
base_url = '{ENDPOINT}'
secret = 'fixture-key'
"
    ));
    let secret = f.config.join("secrets.toml");
    write(&secret, format!("fixture-key = '{SECRET}'\n"));
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    (marker, secret)
}

#[test]
fn empty_bare_and_explicit_lists_are_read_only_and_json_is_versioned() {
    let f = Fixture::new();
    let before = snapshot(&f.sandbox.0);
    let bare = bounded(isolated(&f, PRYCE).env("PRYCE_CONFIG_DIR", &f.config));
    success(&bare);
    assert!(bare.stderr.is_empty(), "{bare:?}");
    let show = call(&f, &["show"]);
    success(&show);
    assert_eq!(bare.stdout, show.stdout);
    for args in [&["--json"][..], &["--json", "show"], &["show", "--json"]] {
        let report = json_report(&call(&f, args), "list", 0, false);
        assert_eq!(report["profiles"], json!([]), "{report}");
        assert_eq!(report["issues"], json!([]), "{report}");
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn list_sorts_unique_local_sources_and_live_registrations_without_probes() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, secret) = privacy_fixture(&f, &url);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fixture'\n",
    );
    let project = f.sandbox.join("checkout");
    let project_file = project.join(".pryce.toml");
    write(&project_file, "[profiles.pi-work]\nmodel = 'fixture'\n");
    success(&bounded(
        manage(&f, &["apply", PROFILE])
            .arg("--project")
            .arg(&project),
    ));
    let root = f.data.join(ROOT);
    let auth = root.join("auth.json");
    write(&auth, format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#));

    for name in ["zulu", "ghost"] {
        success(&call(&f, &["init", name, "--host", "pi"]));
        success(&call(&f, &["apply", name]));
        if name == "ghost" {
            success(&call(&f, &["clean", name]));
        }
        fs::remove_file(f.config.join(format!("profiles/{name}.toml"))).unwrap();
    }
    let foreign = f.sandbox.join("foreign config");
    write(&foreign.join("config.local.toml"), LOCAL_TOML);
    write(&foreign.join("profiles/foreign.toml"), "host = 'pi'\n");
    success(&bounded(
        isolated(&f, PRYCE)
            .arg("--config-dir")
            .arg(&foreign)
            .args(["apply", "foreign"]),
    ));

    write(&f.config.join("profiles/alpha.toml"), "host = 'pi'\n");
    write(
        &f.config.join(LOCAL_PROFILE),
        "# Companion to an existing source.\n",
    );
    write(
        &f.config.join("profiles/companion.local.toml"),
        "# Standalone companion.\n",
    );
    let before = snapshot(&f.sandbox.0);
    let watched = watch_reads(&[secret, auth, root.join("models.json"), project_file]);
    let output = call(&f, &["show", "--json"]);
    assert_unread(&watched);
    probe.untouched();
    absent(&marker);
    no_echo(
        &output,
        &[
            SECRET,
            AUTH_VALUE,
            &url,
            ENDPOINT,
            ENV_VALUE,
            HELPER_ARG,
            HOST_OUTPUT,
        ],
    );
    let report = json_report(&output, "list", 0, false);
    let names: Vec<_> = report["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["alpha", PROFILE, "zulu"], "{report}");
    let managed = &report["profiles"][1];
    for field in ["credentials", "proxy", "project"] {
        assert_eq!(managed[field], "not_checked", "{report}");
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn profile_scan_errors_are_distinct_from_an_empty_inventory() {
    let f = Fixture::new();
    write(
        &f.config.join("profiles"),
        "fixture occupies the directory\n",
    );
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["show", "--json"]);
    let report = json_report(&output, "list", 1, false);
    assert_eq!(report["profiles"], json!([]), "{report}");
    assert_eq!(report["issues"][0]["code"], "scan_failed", "{report}");
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn json_management_and_usage_errors_have_a_single_report() {
    let f = Fixture::new();
    install_probe_pi(&f);
    let init = call(
        &f,
        &["--json", "init", PROFILE, "--host", "pi", "--no-input"],
    );
    profile(&json_report(&init, "init", 0, false), PROFILE);

    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["apply", PROFILE, "--dry-run", "--json"]);
    let entry = profile(&json_report(&output, "apply", 0, true), PROFILE);
    assert_eq!(entry["publication"], "would_publish");
    assert_eq!(snapshot(&f.sandbox.0), before);

    for (command, args) in [
        ("apply", &["--json", "apply"][..]),
        (
            "apply",
            &["apply", PROFILE, "--restore", "--install", "--json"],
        ),
        (
            "apply",
            &[
                "--json",
                "apply",
                PROFILE,
                "--restore",
                "--project",
                PRIVATE_FIXTURE_VALUE,
            ],
        ),
        ("show", &["show", PROFILE, "--json", "--json"]),
    ] {
        let output = call(&f, args);
        no_echo(&output, &[PRIVATE_FIXTURE_VALUE]);
        let report = json_report(&output, command, 2, false);
        assert_eq!(report["issues"][0]["code"], "invalid_arguments", "{report}");
        assert_eq!(snapshot(&f.sandbox.0), before);
    }

    let output = call(&f, &["apply", PROFILE, "--json"]);
    let entry = profile(&json_report(&output, "apply", 0, false), PROFILE);
    assert_eq!(entry["publication"], "published");
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["clean", PROFILE, "--json", "--dry-run"]);
    profile(&json_report(&output, "clean", 0, true), PROFILE);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let output = call(&f, &["clean", PROFILE, "--json"]);
    profile(&json_report(&output, "clean", 0, false), PROFILE);
    absent(&f.entry());
}

#[test]
fn json_usage_error_reports_the_command_before_an_invalid_argument() {
    let f = Fixture::new();
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["apply", "init", "--bogus", "--json"]);
    let report = json_report(&output, "apply", 2, false);
    assert_eq!(report["issues"][0]["code"], "invalid_arguments", "{report}");
    no_echo(&output, &["--bogus"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn malformed_machine_config_is_reported_as_a_source_error() {
    let f = fixture();
    install_probe_pi(&f);
    f.configured(&format!("{LOCAL_TOML}[proxies.{PRIVATE_FIXTURE_VALUE}\n"));
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["apply", PROFILE, "--json"]);
    let report = json_report(&output, "apply", 1, false);
    let issues = report["issues"].as_array().unwrap();
    assert!(
        issues.iter().any(|issue| issue["code"] == "config_invalid"),
        "{report}"
    );
    assert!(
        issues
            .iter()
            .all(|issue| issue["code"] != "proxy_unavailable"),
        "{report}"
    );
    no_echo(&output, &[PRIVATE_FIXTURE_VALUE]);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn json_show_reports_source_errors_even_without_any_publication() {
    let f = fixture();
    install_probe_pi(&f);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'unknown'\n",
    );
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["show", PROFILE, "--json"]);
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["config"], "invalid", "{report}");
    assert_eq!(entry["applied"], "missing", "{report}");
    let text = call(&f, &["show", PROFILE]);
    failure(&text);
    let diagnostic = String::from_utf8(text.stderr).unwrap();
    for required in ["Config: invalid", "Applied: missing", "Pi: ready"] {
        assert!(diagnostic.contains(required), "{diagnostic}");
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn json_show_reports_both_invalid_sources_and_a_damaged_publication() {
    let f = fixture();
    install_probe_pi(&f);
    success(&call(&f, &["apply", PROFILE]));
    fs::remove_file(f.bin.join(LOCATOR)).unwrap();
    write(
        &f.config.join(PROFILE_TOML),
        format!("host = [{PRIVATE_FIXTURE_VALUE}\n"),
    );

    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["show", PROFILE, "--json"]);
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["config"], "invalid", "{report}");
    assert_eq!(entry["applied"], "unknown", "{report}");
    let issues = report["issues"].as_array().unwrap();
    for code in ["config_invalid", "publication_invalid"] {
        assert!(issues.iter().any(|issue| issue["code"] == code), "{report}");
    }
    no_echo(&output, &[PRIVATE_FIXTURE_VALUE]);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn named_show_redacts_values_and_keeps_publication_current_when_a_secret_disappears() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, secret) = privacy_fixture(&f, &url);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fixture'\n",
    );
    success(&call(&f, &["apply", PROFILE]));
    let auth = f.data.join(ROOT).join("auth.json");
    write(&auth, format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#));

    let shown = |status| {
        let before = snapshot(&f.sandbox.0);
        let output = call(&f, &["show", PROFILE, "--json"]);
        no_echo(
            &output,
            &[
                SECRET,
                AUTH_VALUE,
                &url,
                ENDPOINT,
                ENV_VALUE,
                HELPER_ARG,
                HOST_OUTPUT,
            ],
        );
        let report = json_report(&output, "show", status, false);
        let entry = profile(&report, PROFILE);
        assert_eq!(entry["config"], "valid", "{report}");
        assert_eq!(entry["applied"], "current", "{report}");
        assert_eq!(entry["recovery"], "none", "{report}");
        assert_eq!(snapshot(&f.sandbox.0), before);
        absent(&marker);
        report
    };
    shown(0);
    probe.connected();
    fs::remove_file(secret).unwrap();
    let report = shown(1);
    let again = shown(1);
    assert_eq!(report["issues"], again["issues"]);
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| { issue["code"] == "credential_unavailable" }),
        "{report}"
    );
    let launch = bounded(&mut launch(&f, &f.sandbox.0));
    failure(&launch);
    absent(&marker);
}

#[test]
fn launch_forwards_json_and_restore_flags_to_the_host() {
    let f = Fixture::new();
    f.publish();
    let args = ["--json", "--restore", "--dry-run"].map(OsString::from);
    let output = handoff(&mut f.sandbox.command(f.entry()), &args);
    assert_eq!(output.status.code(), Some(37));
    for arg in &args {
        assert!(
            output
                .stdout
                .split(|byte| *byte == 0)
                .any(|field| field == arg.as_encoded_bytes()),
            "{output:?}"
        );
    }
}

#[test]
fn json_show_stops_at_foreign_ownership_before_reading_project_or_recovery_data() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fixture'\n",
    );
    success(&call(&f, &["apply", PROFILE]));
    write(
        &f.config.join(LOCAL_PROFILE),
        "[env]\nEDITOR = 'next-value'\n",
    );
    success(&call(&f, &["apply", PROFILE]));

    let foreign = f.sandbox.join("foreign config");
    write(&foreign.join("config.local.toml"), LOCAL_TOML);
    write(&foreign.join(PROFILE_TOML), "host = 'pi'\n");
    let secret = foreign.join("secrets.toml");
    write(&secret, format!("fixture-key = '{SECRET}'\n"));
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let checkout = f.sandbox.join("foreign checkout");
    let source = checkout.join(".pryce.toml");
    write(
        &source,
        "[profiles.pi-work]\nmodel = 'private-project-input'\n",
    );
    let root = f.data.join(ROOT);
    let auth = root.join("auth.json");
    write(&auth, format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#));
    let backup = f.data.join("compiled/backups/last").join(PROFILE);
    let mut watched = vec![
        checkout.clone(),
        source,
        secret,
        auth,
        root.join("models.json"),
    ];
    let mut stored: Vec<_> = fs::read_dir(&backup)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    assert!(!stored.is_empty());
    watched.push(backup);
    watched.append(&mut stored);

    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&watched);
    let output = bounded(
        isolated(&f, PRYCE)
            .args(["show", PROFILE, "--json", "--config-dir"])
            .arg(&foreign)
            .arg("--project")
            .arg(&checkout),
    );
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    no_echo(
        &output,
        &[SECRET, AUTH_VALUE, &url, ENDPOINT, "private-project-input"],
    );
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["applied"], "unknown", "{report}");
    assert!(
        entry.get("project_id").is_none_or(Value::is_null),
        "{report}"
    );
    assert_eq!(
        report["issues"][0]["code"], "ownership_conflict",
        "{report}"
    );
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn show_stops_before_credentials_and_proxy_probes_when_an_overlay_is_replaced() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, secret) = privacy_fixture(&f, &url);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fixture'\n",
    );
    let checkout = f.sandbox.join("registered checkout");
    write(
        &checkout.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fixture'\n",
    );
    let in_project = |args| bounded(manage(&f, args).arg("--project").arg(&checkout));
    success(&in_project(&["apply", PROFILE][..]));
    let healthy = in_project(&["show", PROFILE]);
    success(&healthy);
    probe.connected();
    absent(&marker);

    let compiled = overlay(&f, PROFILE, &checkout);
    let saved = f.sandbox.join("original overlay");
    fs::rename(&compiled, &saved).unwrap();
    fs::copy(&saved, &compiled).unwrap();
    assert_eq!(fs::read(&compiled).unwrap(), fs::read(&saved).unwrap());
    assert_ne!(file_receipt(&compiled), file_receipt(&saved));

    let root = f.data.join(ROOT);
    let auth = root.join("auth.json");
    write(&auth, format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#));
    let watched = [secret, auth, root.join("models.json")];
    let before = snapshot(&f.sandbox.0);
    let inspect = |args| {
        let watch = watch_reads(&watched);
        let output = in_project(args);
        assert_unread(&watch);
        probe.untouched();
        absent(&marker);
        no_echo(
            &output,
            &[SECRET, AUTH_VALUE, &url, ENDPOINT, HELPER_ARG, HOST_OUTPUT],
        );
        assert_eq!(snapshot(&f.sandbox.0), before);
        output
    };
    let output = inspect(&["show", PROFILE, "--json"]);
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["config"], "valid", "{report}");
    assert_eq!(entry["project"], "unknown", "{report}");
    assert_eq!(
        entry["matched_project_root"],
        checkout.to_str().unwrap(),
        "{report}"
    );
    assert_eq!(entry["credentials"], "not_checked", "{report}");
    assert_eq!(entry["proxy"], "not_checked", "{report}");
    assert!(
        entry.get("login_command").is_none_or(Value::is_null),
        "{report}"
    );
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "project_conflict"),
        "{report}"
    );

    let output = inspect(&["show", PROFILE]);
    failure(&output);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains(compiled.to_str().unwrap()),
        "{diagnostic}"
    );
    assert!(!diagnostic.contains("/login"), "{diagnostic}");
}

#[test]
fn show_finds_same_binary_path_shadowing_and_only_hints_at_a_verified_login_entry() {
    let mut f = fixture();
    let quoted_tools = "installed tools' copy";
    f.configured(&LOCAL_TOML.replace("'../installed tools'", "\"../installed tools' copy\""));
    f.tools = f.sandbox.join(quoted_tools);
    let host = f.install_pi();
    let marker = f.sandbox.join("host ran");
    executable(
        &host,
        &format!(
            "#!/bin/sh\n: > \"{}\"\nprintf '%s\\n' '{HOST_OUTPUT}'\n",
            marker.display()
        ),
    );
    success(&call(&f, &["apply", PROFILE]));
    let nonexec = f.sandbox.join("nonexecutable bin");
    let shadow = f.sandbox.join("shadow bin");
    write(&nonexec.join(PROFILE), "not executable\n");
    fs::create_dir(&shadow).unwrap();
    let shadow_entry = shadow.join(PROFILE);
    symlink(PRYCE, &shadow_entry).unwrap();
    let show = |dirs: &[&Path]| {
        bounded(manage(&f, &["show", PROFILE]).env("PATH", std::env::join_paths(dirs).unwrap()))
    };
    let before = snapshot(&f.sandbox.0);
    let paths = &[nonexec.as_path(), shadow.as_path(), f.bin.as_path()];
    let output = show(paths);
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    for required in [
        shadow_entry.to_str().unwrap(),
        "/login",
        "--version",
        env!("CARGO_PKG_VERSION"),
    ] {
        assert!(report.contains(required), "{report}");
    }
    assert!(report.to_ascii_lowercase().contains("shadow"), "{report}");
    let clear = show(&[nonexec.as_path(), f.bin.as_path()]);
    success(&clear);
    assert!(!String::from_utf8_lossy(&clear.stdout).contains(shadow_entry.to_str().unwrap()));
    let inspect = || call(&f, &["show", PROFILE, "--json"]);
    let output = inspect();
    let entry = profile(&json_report(&output, "show", 0, false), PROFILE);
    let login = entry["login_command"].as_str().unwrap();
    let version = entry["pi_version_command"].as_str().unwrap();
    assert_eq!(
        literal_shell_words(login),
        [
            format!("PI_CODING_AGENT_DIR={}", f.data.join(ROOT).display()),
            host.display().to_string(),
        ]
    );
    assert_eq!(
        literal_shell_words(version),
        [host.display().to_string(), "--version".into()]
    );
    assert_eq!(snapshot(&f.sandbox.0), before);
    absent(&marker);
    no_echo(&output, &[HOST_OUTPUT]);

    let locator = f.bin.join(LOCATOR);
    let detached = f.sandbox.join("detached locator");
    fs::rename(&locator, &detached).unwrap();
    fs::copy(&detached, &locator).unwrap();
    let before = snapshot(&f.sandbox.0);
    let output = show(paths);
    failure(&output);
    let report = String::from_utf8_lossy(&output.stderr);
    assert!(report.contains("Applied: unknown"), "{report}");
    assert_eq!(snapshot(&f.sandbox.0), before);
    absent(&marker);

    fs::rename(host, f.sandbox.join("detached Pi")).unwrap();
    let output = inspect();
    let entry = profile(&json_report(&output, "show", 1, false), PROFILE);
    assert!(
        entry.get("login_command").is_none_or(Value::is_null),
        "{entry}"
    );
}

const FIXTURE_MODEL: &str = "host = 'pi'\n[settings]\nmodel = 'fixture'\n";
const RESTORE_PREVIEW_JSON: &[&str] = &["apply", PROFILE, "--restore", "--dry-run", "--json"];

fn issue_remedy<'a>(report: &'a Value, code: &str) -> &'a str {
    let issue = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == code && issue["severity"] == "error")
        .unwrap_or_else(|| panic!("missing {code}: {report}"));
    assert_eq!(issue["profile"], PROFILE, "{report}");
    issue["remedy"].as_str().unwrap()
}

fn assert_remedy_mentions(remedy: &str, alternatives: &[&str]) {
    let lower = remedy.to_ascii_lowercase();
    assert!(
        alternatives.iter().any(|word| lower.contains(word)),
        "expected one of {alternatives:?} in {remedy:?}"
    );
}

fn assert_named_action(remedy: &str, action: &str) {
    let words = remedy
        .split_whitespace()
        .map(|word| word.trim_matches(['\'', '"', '`', '.', ',', ';', ')']))
        .collect::<Vec<_>>();
    assert!(
        words.windows(2).any(|pair| pair == [action, PROFILE]),
        "missing {action} {PROFILE}: {remedy}"
    );
}

fn assert_private_fixture_output(output: &Output, url: &str) {
    no_echo(
        output,
        &[
            SECRET,
            AUTH_VALUE,
            url,
            ENDPOINT,
            ENV_VALUE,
            HELPER_ARG,
            HOST_OUTPUT,
        ],
    );
}

fn show_with_backup_and_publication_problem(moved: bool) {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, secret) = privacy_fixture(&f, &url);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    write(
        &f.config.join(LOCAL_PROFILE),
        "[env]\nPAGER = 'second-publication'\n",
    );
    success(&call(&f, &["apply", PROFILE]));
    let intact = snapshot(&f.sandbox.0);
    json_report(&call(&f, RESTORE_PREVIEW_JSON), "apply", 0, true);
    assert_eq!(snapshot(&f.sandbox.0), intact);

    if moved {
        let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
        f.configured(&local.replace("../launch bin", "../new launch bin"));
    } else {
        fs::remove_file(f.bin.join(LOCATOR)).unwrap();
    }
    let root = f.data.join(ROOT);
    let auth = root.join("auth.json");
    write(&auth, format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#));
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret, auth, root.join("models.json")]);
    let json = call(&f, &["show", PROFILE, "--json"]);
    let text = call(&f, &["show", PROFILE]);
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_private_fixture_output(&json, &url);
    assert_private_fixture_output(&text, &url);
    failure(&text);
    assert_eq!(text.status.code(), Some(1));
    let diagnostic = String::from_utf8(text.stderr).unwrap();

    let preview = call(&f, &["clean", PROFILE, "--dry-run", "--json"]);
    let clean = profile(&json_report(&preview, "clean", 0, true), PROFILE);
    assert_eq!(clean["launcher_path"], f.entry().to_str().unwrap());
    if !moved {
        json_report(&call(&f, RESTORE_PREVIEW_JSON), "apply", 1, true);
    }
    assert_eq!(snapshot(&f.sandbox.0), before);

    let report = json_report(&json, "show", 1, false);
    let entry = profile(&report, PROFILE);
    let applied = if moved { "outdated" } else { "unknown" };
    assert_eq!(entry["applied"], applied, "{report}");
    assert!(
        diagnostic.contains(&format!("Applied: {applied}")),
        "{diagnostic}"
    );
    for (field, expected) in [
        ("config", "valid"),
        ("binary", "ready"),
        ("credentials", "not_checked"),
        ("proxy", "not_checked"),
    ] {
        assert_eq!(entry[field], expected, "{report}");
    }
    assert!(entry["login_command"].is_null(), "{report}");
    let remedy = issue_remedy(&report, "publication_invalid");
    if !moved {
        assert_eq!(entry["recovery"], "unknown", "{report}\n{diagnostic}");
    }
    for advice in [remedy, &diagnostic] {
        assert!(!advice.contains("--restore"), "{advice}");
        if moved {
            assert_named_action(advice, "clean");
            let (_, after_clean) = advice.split_once(&format!("clean {PROFILE}")).unwrap();
            assert_remedy_mentions(after_clean, &["apply"]);
            assert_remedy_mentions(
                advice,
                &["original", "previous", "old", f.bin.to_str().unwrap()],
            );
        } else if !advice.contains(&format!("clean {PROFILE}")) {
            assert_remedy_mentions(advice, &["replace", "restore", "recreate"]);
            assert_remedy_mentions(advice, &["locator", "managed output"]);
        }
    }
}

#[test]
fn followup_missing_locator_with_backup_does_not_offer_restore() {
    show_with_backup_and_publication_problem(false);
}

#[test]
fn followup_moved_paths_with_backup_point_to_clean_then_apply() {
    show_with_backup_and_publication_problem(true);
}

#[derive(Clone, Copy, Debug)]
enum OmittedAccountFault {
    MissingPi,
    ReplacedBackup,
    MissingRequiredKey,
    UnreadableKeys,
}

fn show_after_omitting_an_optional_account(fault: OmittedAccountFault) {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, secret) = privacy_fixture(&f, &url);
    let checkout = f.sandbox.join("registered checkout");
    write(
        &checkout.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fixture'\n",
    );
    write(
        &f.config.join(PROFILE_TOML),
        format!("{FIXTURE_MODEL}models = ['fixture', 'review']\n"),
    );
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    write(
        &f.config.join("config.local.toml"),
        format!(
            "{local}[models.review]\nid = 'review-model'\naccount = 'optional'\n\
             [accounts.optional]\nprovider = 'optional-gateway'\nmode = 'secret'\n\
             protocol = 'openai-completions'\nbase_url = '{ENDPOINT}/optional'\n\
             secret = 'optional-key'\n"
        ),
    );
    let in_project = |args| bounded(manage(&f, args).arg("--project").arg(&checkout));
    success(&in_project(&["apply", PROFILE][..]));
    write(
        &f.config.join(LOCAL_PROFILE),
        "[env]\nPAGER = 'second-publication'\n",
    );
    success(&in_project(&["apply", PROFILE]));
    let root = f.data.join(ROOT);
    write(
        &root.join("auth.json"),
        format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#),
    );
    let models: Value =
        serde_json::from_slice(&fs::read(root.join("models.json")).unwrap()).unwrap();
    assert!(models["providers"].get("fixture-gateway").is_some());
    assert!(models["providers"].get("optional-gateway").is_none());

    let intact = snapshot(&f.sandbox.0);
    for project in ["not_checked", "current"] {
        let output = if project == "current" {
            in_project(&["show", PROFILE, "--json"])
        } else {
            call(&f, &["show", PROFILE, "--json"])
        };
        probe.connected();
        assert_private_fixture_output(&output, &url);
        let report = json_report(&output, "show", 0, false);
        let entry = profile(&report, PROFILE);
        for (field, expected) in [
            ("applied", "current"),
            ("project", project),
            ("proxy", "ready"),
            ("recovery", "available"),
        ] {
            assert_eq!(entry[field], expected, "{report}");
        }
    }
    assert_eq!(snapshot(&f.sandbox.0), intact);
    absent(&marker);

    let (code, binary, credentials, recovery, applied) = match fault {
        OmittedAccountFault::MissingPi => {
            fs::remove_file(f.tools.join(SELECTED_PI)).unwrap();
            (
                "pi_unavailable",
                "unavailable",
                "ready",
                "available",
                "current",
            )
        }
        OmittedAccountFault::ReplacedBackup => {
            let owner: Value =
                serde_json::from_slice(&fs::read(f.data.join(OWNER)).unwrap()).unwrap();
            let receipt = &owner["backup"];
            let token = receipt["token"].as_str().unwrap();
            let backup = f
                .data
                .join("compiled/backups/last")
                .join(PROFILE)
                .join(format!("{token}.json"));
            assert_eq!(file_receipt(&backup)["inode"], receipt["id"]["inode"]);
            let original = f.sandbox.join("original backup");
            fs::rename(&backup, &original).unwrap();
            fs::copy(&original, &backup).unwrap();
            assert_ne!(file_receipt(&backup), file_receipt(&original));
            (
                "recovery_unavailable",
                "ready",
                "ready",
                "unknown",
                "current",
            )
        }
        OmittedAccountFault::MissingRequiredKey => {
            fs::remove_file(secret).unwrap();
            (
                "credential_unavailable",
                "ready",
                "unavailable",
                "available",
                "current",
            )
        }
        OmittedAccountFault::UnreadableKeys => {
            fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
            (
                "credential_unavailable",
                "ready",
                "unknown",
                "available",
                "unknown",
            )
        }
    };
    let before = snapshot(&f.sandbox.0);
    let named = call(&f, &["show", PROFILE, "--json"]);
    probe.connected();
    let selected = in_project(&["show", PROFILE, "--json"]);
    probe.connected();
    let outputs = [named, selected];
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);

    let reports = outputs.map(|output| {
        assert_private_fixture_output(&output, &url);
        json_report(&output, "show", 1, false)
    });
    for report in &reports {
        issue_remedy(report, code);
        let entry = profile(report, PROFILE);
        for (field, expected) in [
            ("config", "valid"),
            ("binary", binary),
            ("credentials", credentials),
            ("recovery", recovery),
            ("proxy", "ready"),
            ("applied", applied),
        ] {
            assert_eq!(entry[field], expected, "{fault:?}, {field}: {reports:?}");
        }
        assert!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .all(|issue| issue["code"] != "publication_outdated"),
            "{fault:?}: {report}"
        );
    }
    assert_eq!(
        reports[0]["profiles"][0]["project"], "not_checked",
        "{reports:?}"
    );
    let project = &reports[1]["profiles"][0];
    if matches!(fault, OmittedAccountFault::UnreadableKeys) {
        assert_ne!(project["project"], "outdated", "{reports:?}");
    } else {
        assert_eq!(project["project"], "current", "{reports:?}");
    }
    assert_eq!(project["matched_project_root"], checkout.to_str().unwrap());
}

#[test]
fn followup_omitted_account_does_not_make_missing_pi_outdated() {
    show_after_omitting_an_optional_account(OmittedAccountFault::MissingPi);
}

#[test]
fn followup_omitted_account_does_not_make_bad_backup_outdated() {
    show_after_omitting_an_optional_account(OmittedAccountFault::ReplacedBackup);
}

#[test]
fn followup_omitted_account_does_not_make_missing_required_key_outdated() {
    show_after_omitting_an_optional_account(OmittedAccountFault::MissingRequiredKey);
}

#[test]
fn followup_unreadable_keys_do_not_guess_optional_account_absence() {
    show_after_omitting_an_optional_account(OmittedAccountFault::UnreadableKeys);
}

#[test]
fn followup_show_reports_rebinding_after_restore_even_without_pi() {
    const REBOUND: &str = "http://127.0.0.1:9/private-rebound-endpoint";
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let explicit = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    f.configured(LOCAL_TOML);
    success(&call(&f, &["apply", PROFILE]));
    f.configured(&explicit);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    success(&call(&f, &["apply", PROFILE, "--restore"]));
    let root = f.data.join(ROOT);
    write(
        &root.join("auth.json"),
        format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#),
    );

    let original_binding = call(&f, &["show", PROFILE, "--json"]);
    probe.connected();
    let report = json_report(&original_binding, "show", 0, false);
    assert_eq!(profile(&report, PROFILE)["proxy"], "ready", "{report}");
    assert_private_fixture_output(&original_binding, &url);

    f.configured(&explicit.replace(ENDPOINT, REBOUND));
    fs::remove_file(f.tools.join(SELECTED_PI)).unwrap();
    let before = snapshot(&f.sandbox.0);
    let preview = call(&f, &["apply", PROFILE, "--dry-run", "--json"]);
    probe.untouched();
    let show = call(&f, &["show", PROFILE, "--json"]);
    probe.connected();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    for output in [&preview, &show] {
        assert_private_fixture_output(output, &url);
        no_echo(output, &[REBOUND]);
    }
    let preview = json_report(&preview, "apply", 1, true);
    let show = json_report(&show, "show", 1, false);
    let entry = profile(&show, PROFILE);
    assert_eq!(entry["binary"], "unavailable", "{show}");
    assert_eq!(entry["proxy"], "ready", "{show}");
    assert!(entry["login_command"].is_null(), "{show}");
    issue_remedy(&show, "pi_unavailable");
    for report in [&preview, &show] {
        let remedy = issue_remedy(report, "native_conflict");
        assert_remedy_mentions(remedy, &["provider id", "provider identifier"]);
        assert_remedy_mentions(remedy, &["distinct", "different", "new", "unused"]);
    }
}

fn json_apply_rejections(f: &Fixture, args: &[&str], forbidden: &[&str]) -> [Value; 2] {
    let before = snapshot(&f.sandbox.0);
    [true, false].map(|dry_run| {
        let mut cmd = manage(f, &["apply", PROFILE, "--json"]);
        cmd.args(args);
        if dry_run {
            cmd.arg("--dry-run");
        }
        let output = bounded(&mut cmd);
        assert_eq!(snapshot(&f.sandbox.0), before);
        no_echo(&output, forbidden);
        json_report(&output, "apply", 1, dry_run)
    })
}

#[test]
fn followup_json_l5_proxy_points_to_local_project_configuration() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let checkout = f.sandbox.join("checkout");
    write(
        &checkout.join(".pryce.toml"),
        format!("[profiles.pi-work]\nproxy = '{PRIVATE_FIXTURE_VALUE}'\n"),
    );
    let reports = json_apply_rejections(
        &f,
        &["--project", checkout.to_str().unwrap()],
        &[PRIVATE_FIXTURE_VALUE, &url, SECRET],
    );
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "project_invalid");
        assert_remedy_mentions(remedy, &["l6", "local project", "projects/"]);
        assert!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .all(|issue| issue["code"] != "proxy_unavailable"),
            "{report}"
        );
    }
}

#[test]
fn followup_json_unknown_default_model_points_to_model_configuration() {
    let f = fixture();
    install_probe_pi(&f);
    write(
        &f.config.join(PROFILE_TOML),
        format!("host = 'pi'\n[settings]\nmodel = '{PRIVATE_FIXTURE_VALUE}'\n"),
    );
    for report in json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE]) {
        let remedy = issue_remedy(&report, "config_invalid");
        assert_remedy_mentions(remedy, &["model"]);
        assert_named_action(remedy, "show");
    }
}

#[test]
fn followup_json_missing_asset_points_to_asset_configuration() {
    let f = fixture();
    install_probe_pi(&f);
    write(
        &f.config.join("config.toml"),
        format!("[common]\nprompts = ['{PRIVATE_FIXTURE_VALUE}']\n"),
    );
    for report in json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE]) {
        let remedy = issue_remedy(&report, "config_invalid");
        assert_remedy_mentions(remedy, &["asset", "prompt"]);
        assert_named_action(remedy, "show");
    }
}

#[test]
fn followup_json_install_path_conflict_explains_how_to_separate_paths() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    f.configured(&local.replace("../installed tools", "../state files/compiled/overlap"));
    let reports = json_apply_rejections(&f, &["--install"], &[&url, SECRET, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "installation_conflict");
        assert_remedy_mentions(remedy, &["tools_dir"]);
        assert_remedy_mentions(remedy, &["separat", "outside", "overlap", "protected"]);
    }
}

#[test]
fn followup_json_edited_native_row_suggests_preserving_and_moving_the_edit() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    let models_path = f.data.join(ROOT).join("models.json");
    let mut models: Value = serde_json::from_slice(&fs::read(&models_path).unwrap()).unwrap();
    models["providers"]["fixture-gateway"]["baseUrl"] = json!(PRIVATE_FIXTURE_VALUE);
    write(&models_path, serde_json::to_vec_pretty(&models).unwrap());

    let reports = json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE, ENDPOINT, SECRET, &url]);
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "native_conflict");
        assert_remedy_mentions(remedy, &["back up", "backup", "save", "preserv"]);
        assert_remedy_mentions(remedy, &["move", "remove", "restore"]);
        assert_remedy_mentions(remedy, &["row", "models.json", "provider"]);
    }
}

#[test]
fn followup_json_clean_compiled_asset_conflict_suggests_moving_the_replacement() {
    let f = fixture();
    install_probe_pi(&f);
    let asset = "assets/prompts/selected.md";
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['selected']\n",
    );
    write(&f.config.join(asset), "Original prompt.\n");
    success(&call(&f, &["apply", PROFILE]));
    let root = native_state(&f.data);
    let generations = f.data.join("compiled/assets").join(PROFILE);
    let mut entries = fs::read_dir(generations)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let compiled = entries.next().unwrap().join(asset);
    assert!(entries.next().is_none());
    let original = f.sandbox.join("original prompt");
    fs::rename(&compiled, &original).unwrap();
    write(&compiled, PRIVATE_FIXTURE_VALUE);

    let before = snapshot(&f.sandbox.0);
    let preview = call(&f, &["clean", PROFILE, "--dry-run", "--json"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let saved = [&compiled, &original, &root, &f.config].map(|path| snapshot(path));
    let actual = call(&f, &["clean", PROFILE, "--json"]);
    assert_eq!(
        [&compiled, &original, &root, &f.config].map(|path| snapshot(path)),
        saved
    );
    for (output, dry_run) in [(preview, true), (actual, false)] {
        no_echo(&output, &[PRIVATE_FIXTURE_VALUE]);
        let report = json_report(&output, "clean", 1, dry_run);
        let remedy = issue_remedy(&report, "cleanup_failed");
        assert_remedy_mentions(remedy, &["move", "relocat"]);
        assert_remedy_mentions(remedy, &["retry", "repeat", "clean pi-work", "rerun"]);
    }
}

const REBOUND_ENDPOINT: &str = "http://127.0.0.1:9/private-rebound-secret";
const REBOUND_ENV_ENDPOINT: &str = "http://127.0.0.1:9/private-rebound-env";
const ENV_CREDENTIAL: &str = "fixture-private-env-credential";

fn show_with_unreadable_secret(f: &Fixture, probe: &Probe, with_env_key: bool) -> Value {
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[f.data.join(ROOT).join("auth.json")]);
    let mut cmd = manage(f, &["show", PROFILE, "--json"]);
    if with_env_key {
        cmd.env("FIXTURE_API_KEY", ENV_CREDENTIAL);
    }
    let output = bounded(&mut cmd);
    probe.connected();
    assert_unread(&watch);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_private_fixture_output(&output, &probe.url("http"));
    no_echo(
        &output,
        &[REBOUND_ENDPOINT, REBOUND_ENV_ENDPOINT, ENV_CREDENTIAL],
    );
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["config"], "valid", "{report}");
    assert_eq!(entry["credentials"], "unknown", "{report}");
    assert_eq!(entry["proxy"], "ready", "{report}");
    issue_remedy(&report, "credential_unavailable");
    report
}

fn assert_binding_conflict(report: &Value) {
    let remedy = issue_remedy(report, "native_conflict");
    assert_remedy_mentions(remedy, &["provider id", "provider identifier"]);
    assert_remedy_mentions(remedy, &["distinct", "different", "new", "unused"]);
}

fn assert_no_binding_conflict(report: &Value) {
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "native_conflict"),
        "{report}"
    );
}

#[test]
fn followup_unreadable_secret_preserves_required_binding_checks() {
    let f = fixture();
    let probe = Probe::new();
    let (marker, secret) = privacy_fixture(&f, &probe.url("http"));
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    probe.untouched();
    let root = native_state(&f.data);
    write(
        &root.join("auth.json"),
        format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#),
    );
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();

    let reuse = show_with_unreadable_secret(&f, &probe, false);
    assert_eq!(profile(&reuse, PROFILE)["applied"], "current", "{reuse}");
    assert_no_binding_conflict(&reuse);

    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    f.configured(&local.replace(ENDPOINT, REBOUND_ENDPOINT));
    let rebound = show_with_unreadable_secret(&f, &probe, false);
    assert_binding_conflict(&rebound);
    absent(&marker);
}

#[test]
fn followup_unreadable_secret_distinguishes_known_env_from_unknown_optional_secret() {
    let f = fixture();
    let probe = Probe::new();
    let (marker, secret) = privacy_fixture(&f, &probe.url("http"));
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    let local = format!(
        "{local}[models.native]\nid = 'native-model'\naccount = 'native'\n\
         [accounts.native]\nprovider = 'openai'\nmode = 'native'\n\
         [models.env]\nid = 'env-model'\naccount = 'env'\n\
         [accounts.env]\nprovider = 'env-gateway'\nmode = 'env'\n\
         protocol = 'openai-completions'\nbase_url = '{ENDPOINT}/env'\n\
         key_env = 'FIXTURE_API_KEY'\n"
    );
    f.configured(&local);
    let source = f.config.join(PROFILE_TOML);
    let native_default = "host = 'pi'\n[settings]\nmodel = 'native'\n";
    let both_optional = format!("{native_default}models = ['native', 'fixture', 'env']\n");
    write(&source, &both_optional);
    success(&bounded(
        manage(&f, &["apply", PROFILE]).env("FIXTURE_API_KEY", ENV_CREDENTIAL),
    ));
    // Leave both permanent claims, with env omitted from the current publication.
    write(
        &source,
        format!("{native_default}models = ['native', 'env']\n"),
    );
    success(&call(&f, &["apply", PROFILE]));
    probe.untouched();
    let root = native_state(&f.data);
    write(
        &root.join("auth.json"),
        format!(r#"{{"unrelated":"{AUTH_VALUE}"}}"#),
    );
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
    write(&source, both_optional);

    let unknown_secret = local.replacen(ENDPOINT, REBOUND_ENDPOINT, 1);
    f.configured(&unknown_secret);
    let missing_env = show_with_unreadable_secret(&f, &probe, false);
    assert_eq!(
        profile(&missing_env, PROFILE)["applied"],
        "unknown",
        "{missing_env}"
    );
    assert_no_binding_conflict(&missing_env);
    let legal_env = show_with_unreadable_secret(&f, &probe, true);
    assert_eq!(
        profile(&legal_env, PROFILE)["applied"],
        "outdated",
        "{legal_env}"
    );
    assert_no_binding_conflict(&legal_env);

    f.configured(&unknown_secret.replace(&format!("{ENDPOINT}/env"), REBOUND_ENV_ENDPOINT));
    let rebound_env = show_with_unreadable_secret(&f, &probe, true);
    assert_binding_conflict(&rebound_env);
    absent(&marker);
}

#[test]
fn followup_show_reports_missing_pi_and_unreachable_static_proxy_together() {
    let f = fixture();
    let (reserved, down) = closed_url();
    let (marker, _) = privacy_fixture(&f, &down);
    fs::remove_file(f.tools.join(SELECTED_PI)).unwrap();
    // With no helper, an unreachable static candidate must produce a proxy error.
    local_proxy(&f, &format!("candidates = [{down:?}]\n"));
    let before = snapshot(&f.sandbox.0);
    let output = call(&f, &["show", PROFILE, "--json"]);
    reserved.untouched();
    assert_private_fixture_output(&output, &down);
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let report = json_report(&output, "show", 1, false);
    let entry = profile(&report, PROFILE);
    assert_eq!(entry["applied"], "missing", "{report}");
    assert_eq!(entry["binary"], "unavailable", "{report}");
    assert_eq!(entry["proxy"], "unavailable", "{report}");
    assert_remedy_mentions(issue_remedy(&report, "pi_unavailable"), &["executable"]);
    let remedy = issue_remedy(&report, "proxy_unavailable");
    assert_remedy_mentions(remedy, &["proxy"]);
    assert_remedy_mentions(remedy, &["service", "candidate"]);
}

#[test]
fn followup_json_occupied_entry_suggests_moving_it_aside() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&f.entry(), PRIVATE_FIXTURE_VALUE);
    let reports = json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "publication_invalid");
        assert_remedy_mentions(remedy, &["move", "relocat", "rename"]);
        assert_remedy_mentions(remedy, &["entry", "launcher", "file", "symlink"]);
    }
}

#[test]
fn followup_json_unowned_native_root_suggests_a_distinct_identity() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&native_state(&f.data).join("auth.json"), AUTH_VALUE);
    let reports = json_apply_rejections(&f, &[], &[AUTH_VALUE, &url, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "ownership_conflict");
        assert_remedy_mentions(remedy, &["different", "distinct", "separate", "original"]);
        assert_remedy_mentions(remedy, &["profile name", "data directory", "data_dir"]);
    }
}

#[test]
fn followup_json_unreadable_config_suggests_regular_readable_files() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let config = f.config.join("config.toml");
    let target = f.sandbox.join(PRIVATE_FIXTURE_VALUE);
    write(&target, "# A valid file at an unsafe source path.\n");
    fs::remove_file(&config).unwrap();
    symlink(&target, &config).unwrap();
    let reports = json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "config_unreadable");
        assert_remedy_mentions(remedy, &["regular", "symlink", "symbolic link"]);
        assert_remedy_mentions(remedy, &["readable", "permissions"]);
    }
}

#[test]
fn followup_json_install_policy_points_to_the_global_proxy() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    fs::rename(
        f.tools.join("pi/current"),
        f.sandbox.join("detached Pi installation"),
    )
    .unwrap();
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = '{PRIVATE_FIXTURE_VALUE}'\n"
    ));
    write(
        &f.config.join(LOCAL_PROFILE),
        proxy_def(PRIVATE_FIXTURE_VALUE, &url),
    );
    let reports = json_apply_rejections(
        &f,
        &["--install"],
        &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT, HELPER_ARG],
    );
    probe.untouched();
    absent(&marker);
    for report in &reports {
        let remedy = issue_remedy(report, "installation_failed");
        assert_remedy_mentions(remedy, &["global", "l1/l2"]);
        assert_remedy_mentions(remedy, &["proxy"]);
        assert_remedy_mentions(remedy, &["select", "configur", "defin", "correct"]);
    }
}

fn idle_native_fault(update: impl FnOnce(&Fixture), code: &str, remedy_parts: &[&[&str]]) {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    f.configured(&local.replace("proxy = 'route'", "proxy = 'off'"));
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    success(&call(&f, &["clean", PROFILE]));
    update(&f);

    let before = snapshot(&f.sandbox.0);
    let forbidden = [PRIVATE_FIXTURE_VALUE, SECRET, ENDPOINT, &url, HOST_OUTPUT];
    let applied = json_apply_rejections(&f, &[], &forbidden);
    probe.untouched();
    let output = call(&f, &["show", PROFILE, "--json"]);
    probe.untouched();
    no_echo(&output, &forbidden);
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let shown = json_report(&output, "show", 1, false);
    for report in applied.iter().chain([&shown]) {
        let remedy = issue_remedy(report, code);
        for alternatives in remedy_parts {
            assert_remedy_mentions(remedy, alternatives);
        }
    }
}

#[test]
fn followup_json_idle_bad_models_points_to_native_models_file() {
    idle_native_fault(
        |f| {
            write(
                &f.data.join(ROOT).join("models.json"),
                PRIVATE_FIXTURE_VALUE,
            )
        },
        "native_conflict",
        &[&["models.json"], &["repair", "fix", "restore", "correct"]],
    );
}

#[test]
fn followup_json_idle_bad_auth_points_to_native_auth_file() {
    idle_native_fault(
        |f| write(&f.data.join(ROOT).join("auth.json"), PRIVATE_FIXTURE_VALUE),
        "native_conflict",
        &[&["auth.json"], &["repair", "fix", "restore", "correct"]],
    );
}

#[test]
fn followup_json_idle_models_merge_capacity_suggests_reducing_input() {
    idle_native_fault(
        |f| {
            let path = f.data.join(ROOT).join("models.json");
            let mut models: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            models[PRIVATE_FIXTURE_VALUE] = json!("");
            let size = serde_json::to_vec(&models).unwrap().len();
            models[PRIVATE_FIXTURE_VALUE] = json!("x".repeat(256 * 1024 - size));
            write(&path, serde_json::to_vec(&models).unwrap());
            let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
            f.configured(&format!(
                "{local}[models.extra]\nid = 'extra-model'\naccount = 'fixture'\n"
            ));
            write(
                &f.config.join(PROFILE_TOML),
                format!("{FIXTURE_MODEL}models = ['fixture', 'extra']\n"),
            );
        },
        "capacity_exceeded",
        &[&["model"], &["reduce", "trim", "shrink", "remove"]],
    );
}

#[test]
fn unpublished_occupied_output_and_symlink_bin_dir_stay_publication_invalid_in_show() {
    let checkout_case = |f: &Fixture| {
        let checkout = f.sandbox.join("checkout");
        write(
            &checkout.join(".pryce.toml"),
            "[profiles.pi-work]\nmodel = 'fixture'\n",
        );
        checkout
    };

    for occupied_kind in ["launcher", "locator", "spec"] {
        let f = fixture();
        let probe = Probe::new();
        let url = probe.url("http");
        let (marker, _) = privacy_fixture(&f, &url);
        write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
        let checkout = checkout_case(&f);
        let occupied = match occupied_kind {
            "launcher" => f.entry(),
            "locator" => f.bin.join(LOCATOR),
            _ => f.data.join(SPEC),
        };
        write(&occupied, PRIVATE_FIXTURE_VALUE);

        let before = snapshot(&f.sandbox.0);
        let show = call(&f, &["show", PROFILE, "--json"]);
        let show_project = bounded(
            manage(&f, &["show", PROFILE, "--json"])
                .arg("--project")
                .arg(&checkout),
        );
        let applied = json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);
        probe.untouched();
        absent(&marker);
        assert_eq!(snapshot(&f.sandbox.0), before, "{occupied_kind}");

        for output in [&show, &show_project] {
            no_echo(output, &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);
        }
        let show = json_report(&show, "show", 1, false);
        let show_project = json_report(&show_project, "show", 1, false);
        for report in [&show, &show_project, &applied[0], &applied[1]] {
            let remedy = issue_remedy(report, "publication_invalid");
            assert_remedy_mentions(remedy, &["move", "relocat", "rename"]);
            assert_remedy_mentions(remedy, &["entry", "file", "conflict"]);
            assert!(
                report["issues"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|issue| issue["code"] != "ownership_conflict"),
                "{occupied_kind}: {report}"
            );
        }
        for report in [&show, &show_project] {
            let entry = profile(report, PROFILE);
            assert_eq!(entry["recovery"], "none", "{occupied_kind}: {report}");
            assert_eq!(entry["proxy"], "not_checked", "{occupied_kind}: {report}");
            assert_eq!(
                entry["credentials"], "not_checked",
                "{occupied_kind}: {report}"
            );
        }
        assert!(
            profile(&show_project, PROFILE)["project_id"].is_string(),
            "{occupied_kind}: {show_project}"
        );
    }

    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let real_bin = f.sandbox.join("real bin target");
    fs::create_dir(&real_bin).unwrap();
    if f.bin.exists() {
        fs::remove_dir(&f.bin).unwrap();
    }
    symlink(&real_bin, &f.bin).unwrap();
    let before = snapshot(&f.sandbox.0);
    let show = call(&f, &["show", PROFILE, "--json"]);
    let applied = json_apply_rejections(&f, &[], &[&url, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let show = json_report(&show, "show", 1, false);
    assert_eq!(profile(&show, PROFILE)["recovery"], "none", "{show}");
    for report in [&show, &applied[0], &applied[1]] {
        let remedy = issue_remedy(report, "publication_invalid");
        assert_remedy_mentions(remedy, &["symlink", "real", "director"]);
        assert!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .all(|issue| issue["code"] != "ownership_conflict"),
            "{report}"
        );
    }

    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    let checkout = checkout_case(&f);
    write(&native_state(&f.data).join("auth.json"), AUTH_VALUE);
    let before = snapshot(&f.sandbox.0);
    let show = bounded(
        manage(&f, &["show", PROFILE, "--json"])
            .arg("--project")
            .arg(&checkout),
    );
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    no_echo(&show, &[AUTH_VALUE, &url, HOST_OUTPUT]);
    let show = json_report(&show, "show", 1, false);
    issue_remedy(&show, "ownership_conflict");
    let entry = profile(&show, PROFILE);
    assert_eq!(entry["recovery"], "not_checked", "{show}");
    assert!(entry["project_id"].is_null(), "{show}");
}

#[test]
fn partial_clean_with_replaced_entry_reports_partial_and_non_retry_remedy() {
    let f = fixture();
    install_probe_pi(&f);
    success(&call(&f, &["apply", PROFILE]));
    write(&f.config.join(LOCAL_PROFILE), "[env]\nEDITOR = 'second'\n");
    success(&call(&f, &["apply", PROFILE]));
    let root = native_state(&f.data);
    let native_before = snapshot(&root);
    fs::remove_file(f.entry()).unwrap();
    write(&f.entry(), PRIVATE_FIXTURE_VALUE);

    let before = snapshot(&f.sandbox.0);
    let preview = call(&f, &["clean", PROFILE, "--dry-run", "--json"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
    no_echo(&preview, &[PRIVATE_FIXTURE_VALUE]);
    let preview = json_report(&preview, "clean", 1, true);
    let entry = profile(&preview, PROFILE);
    assert_ne!(entry["cleanup"], "cleaned", "{preview}");
    assert_ne!(entry["cleanup"], "partial", "{preview}");
    issue_remedy(&preview, "cleanup_failed");

    let actual = call(&f, &["clean", PROFILE, "--json"]);
    no_echo(&actual, &[PRIVATE_FIXTURE_VALUE]);
    let actual = json_report(&actual, "clean", 1, false);
    let entry = profile(&actual, PROFILE);
    assert_eq!(entry["cleanup"], "partial", "{actual}");
    let remedy = issue_remedy(&actual, "cleanup_failed");
    assert_remedy_mentions(remedy, &["apply"]);
    assert_remedy_mentions(remedy, &["move", "aside"]);
    assert!(
        !remedy.to_ascii_lowercase().contains("retry"),
        "partial clean already finished idle reset: {actual}"
    );
    assert_eq!(
        fs::read_to_string(f.entry()).unwrap(),
        PRIVATE_FIXTURE_VALUE
    );
    absent(&f.bin.join(LOCATOR));
    absent(&f.data.join(SPEC));
    assert_eq!(snapshot(&root), native_before);
    let owner: Value = serde_json::from_slice(&fs::read(f.data.join(OWNER)).unwrap()).unwrap();
    assert_eq!(owner["state"], "idle", "{owner}");
    assert!(owner["backup"].is_null(), "{owner}");
}

#[test]
fn overlapping_managed_config_paths_report_path_remedy_across_commands() {
    let cases = [
        (
            "bin_in_compiled",
            "bin_dir = '../state files/compiled/overlap'\n",
            false,
        ),
        ("config_in_roots", "", true),
    ];
    for (label, extra, nested_config) in cases {
        let f = fixture();
        let probe = Probe::new();
        let url = probe.url("http");
        let (marker, _) = privacy_fixture(&f, &url);
        let (config_dir, extra_local) = if nested_config {
            let nested = f.data.join("roots/nested-config");
            write(&nested.join(PROFILE_TOML), "host = 'pi'\n");
            let data = f.data.to_str().unwrap();
            (
                nested,
                format!("data_dir = '{data}'\nbin_dir = '{}'\n", f.bin.display()),
            )
        } else {
            let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
            let stripped: String = local
                .lines()
                .filter(|line| !line.trim_start().starts_with("bin_dir"))
                .collect::<Vec<_>>()
                .join("\n");
            (f.config.clone(), format!("{extra}{stripped}\n"))
        };
        write(&config_dir.join("config.local.toml"), extra_local);
        let before = snapshot(&f.sandbox.0);
        let run_with = |args: &[&str]| {
            bounded(
                isolated(&f, PRYCE)
                    .arg("--config-dir")
                    .arg(&config_dir)
                    .args(args),
            )
        };
        let show = run_with(&["show", PROFILE, "--json"]);
        let preview = run_with(&["apply", PROFILE, "--dry-run", "--json"]);
        let apply = run_with(&["apply", PROFILE, "--json"]);
        probe.untouched();
        absent(&marker);
        assert_eq!(snapshot(&f.sandbox.0), before, "{label}");

        let reports = [
            json_report(&show, "show", 1, false),
            json_report(&preview, "apply", 1, true),
            json_report(&apply, "apply", 1, false),
        ];
        for report in &reports {
            let remedy = issue_remedy(report, "config_invalid");
            assert_remedy_mentions(remedy, &["bin_dir", "config_dir", "separate path"]);
            let lower = remedy.to_ascii_lowercase();
            assert!(!lower.contains("model alias"), "{label}: {report}");
            assert!(!lower.contains("pryce show"), "{label}: {report}");
        }
    }
}

#[test]
fn unreadable_asset_source_stays_config_unreadable_in_apply_and_show() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['unsafe']\n",
    );
    let target = f.sandbox.join("linked prompt target");
    write(&target, PRIVATE_FIXTURE_VALUE);
    let link = f.config.join("assets/prompts/unsafe.md");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&target, &link).unwrap();

    let before = snapshot(&f.sandbox.0);
    let show = call(&f, &["show", PROFILE, "--json"]);
    let applied = json_apply_rejections(&f, &[], &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    no_echo(&show, &[PRIVATE_FIXTURE_VALUE, &url, HOST_OUTPUT]);

    let show = json_report(&show, "show", 1, false);
    assert_eq!(profile(&show, PROFILE)["config"], "unknown", "{show}");
    for report in [&show, &applied[0], &applied[1]] {
        let remedy = issue_remedy(report, "config_unreadable");
        assert_remedy_mentions(remedy, &["regular", "readable"]);
    }
}

#[test]
fn apply_and_preview_stop_before_sensitive_reads_on_replaced_overlay_or_edited_models() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    let cwd = f.sandbox.join("registered checkout");
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fixture'\n",
    );
    success(&call(
        &f,
        &["apply", PROFILE, "--project", cwd.to_str().unwrap()],
    ));

    let secret = f.config.join("secrets.toml");
    let auth = f.data.join(ROOT).join("auth.json");
    let models = f.data.join(ROOT).join("models.json");
    write(&auth, "{}\n");

    // 1. Replaced project overlay stops apply and preview before secrets.toml or auth.json reads.
    let compiled = overlay(&f, PROFILE, &cwd);
    let saved_overlay = f.sandbox.join("saved overlay");
    fs::rename(&compiled, &saved_overlay).unwrap();
    fs::copy(&saved_overlay, &compiled).unwrap();
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret.clone(), auth.clone()]);
    for (dry_run, args) in [
        (
            true,
            &[
                "apply",
                PROFILE,
                "--project",
                cwd.to_str().unwrap(),
                "--dry-run",
                "--json",
            ][..],
        ),
        (
            false,
            &[
                "apply",
                PROFILE,
                "--project",
                cwd.to_str().unwrap(),
                "--json",
            ][..],
        ),
    ] {
        let doc = json_report(&call(&f, args), "apply", 1, dry_run);
        issue_remedy(&doc, "project_conflict");
    }
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);

    // 2. Unregistered project with an occupied overlay.json stops apply and preview before sensitive reads.
    fs::remove_file(&compiled).unwrap();
    fs::rename(&saved_overlay, &compiled).unwrap();
    let cwd_new = f.sandbox.join("unregistered checkout");
    write(
        &cwd_new.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fixture'\n",
    );
    let stray = overlay(&f, PROFILE, &cwd_new);
    write(&stray, "occupied overlay\n");
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret.clone(), auth.clone()]);
    for (dry_run, args) in [
        (
            true,
            &[
                "apply",
                PROFILE,
                "--project",
                cwd_new.to_str().unwrap(),
                "--dry-run",
                "--json",
            ][..],
        ),
        (
            false,
            &[
                "apply",
                PROFILE,
                "--project",
                cwd_new.to_str().unwrap(),
                "--json",
            ][..],
        ),
    ] {
        let doc = json_report(&call(&f, args), "apply", 1, dry_run);
        issue_remedy(&doc, "project_conflict");
    }
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    fs::remove_file(&stray).unwrap();

    // 3. Edited or missing managed row on a published Profile stops apply and preview before sensitive reads.
    let saved_models = fs::read(&models).unwrap();
    let mut edited: Value = serde_json::from_slice(&saved_models).unwrap();
    edited["providers"]["fixture-gateway"]["baseUrl"] = json!(PRIVATE_FIXTURE_VALUE);
    write(&models, serde_json::to_vec_pretty(&edited).unwrap());
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret.clone(), auth.clone()]);
    for (dry_run, args) in [
        (true, &["apply", PROFILE, "--dry-run", "--json"][..]),
        (false, &["apply", PROFILE, "--json"][..]),
    ] {
        let doc = json_report(&call(&f, args), "apply", 1, dry_run);
        issue_remedy(&doc, "native_conflict");
    }
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);

    write(&models, r#"{"providers":{}}"#);
    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret, auth]);
    for (dry_run, args) in [
        (true, &["apply", PROFILE, "--dry-run", "--json"][..]),
        (false, &["apply", PROFILE, "--json"][..]),
    ] {
        let doc = json_report(&call(&f, args), "apply", 1, dry_run);
        issue_remedy(&doc, "native_conflict");
    }
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn idle_corrupted_models_blocks_show_before_credentials_and_proxy_probe() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    success(&call(&f, &["clean", PROFILE]));

    let secret = f.config.join("secrets.toml");
    let auth = f.data.join(ROOT).join("auth.json");
    write(&auth, "{}\n");
    write(
        &f.data.join(ROOT).join("models.json"),
        PRIVATE_FIXTURE_VALUE,
    );
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();

    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[secret, auth]);
    let output = call(&f, &["show", PROFILE, "--json"]);
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    no_echo(
        &output,
        &[PRIVATE_FIXTURE_VALUE, SECRET, ENDPOINT, &url, HOST_OUTPUT],
    );
    assert_eq!(snapshot(&f.sandbox.0), before);

    let shown = json_report(&output, "show", 1, false);
    let entry = profile(&shown, PROFILE);
    assert_eq!(entry["credentials"], "not_checked", "{shown}");
    assert_eq!(entry["proxy"], "not_checked", "{shown}");
    issue_remedy(&shown, "native_conflict");
}

#[test]
fn moved_paths_report_unknown_recovery_even_with_broken_models() {
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(&f.config.join(PROFILE_TOML), FIXTURE_MODEL);
    success(&call(&f, &["apply", PROFILE]));
    write(
        &f.config.join(PROFILE_TOML),
        format!("{FIXTURE_MODEL}proxy = 'off'\n"),
    );
    success(&call(&f, &["apply", PROFILE]));
    write(
        &f.data.join(ROOT).join("models.json"),
        PRIVATE_FIXTURE_VALUE,
    );
    let new_bin = f.sandbox.join("moved-bin");
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    let stripped: String = local
        .lines()
        .filter(|line| !line.trim_start().starts_with("bin_dir"))
        .collect::<Vec<_>>()
        .join("\n");
    write(
        &f.config.join("config.local.toml"),
        format!("bin_dir = '{}'\n{stripped}\n", new_bin.display()),
    );

    let before = snapshot(&f.sandbox.0);
    let watch = watch_reads(&[
        f.config.join("secrets.toml"),
        f.data.join(ROOT).join("models.json"),
    ]);
    let show = json_report(&call(&f, &["show", PROFILE, "--json"]), "show", 1, false);
    assert_unread(&watch);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);

    let entry = profile(&show, PROFILE);
    assert_eq!(entry["applied"], "outdated", "{show}");
    assert_eq!(entry["recovery"], "unknown", "{show}");
    assert_eq!(entry["credentials"], "not_checked", "{show}");
    assert_eq!(entry["proxy"], "not_checked", "{show}");
    json_report(
        &call(&f, &["apply", PROFILE, "--restore", "--dry-run", "--json"]),
        "apply",
        1,
        true,
    );
}

#[test]
fn snapshot_dir_conflict_and_asset_path_overlap_fail_in_preflight_and_show() {
    // 1. Snapshot parent dir conflict fails dry-run and apply --install before npm or proxy.
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    fs::remove_dir_all(f.tools.join("pi")).unwrap();
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    let no_pi: String = local
        .lines()
        .filter(|line| !line.trim_start().starts_with("executable"))
        .collect::<Vec<_>>()
        .join("\n");
    write(&f.config.join("config.local.toml"), format!("{no_pi}\n"));
    let backups = f.data.join("compiled/backups");
    write(&backups, "occupied");

    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [
        (
            true,
            &["apply", PROFILE, "--install", "--dry-run", "--json"][..],
        ),
        (false, &["apply", PROFILE, "--install", "--json"][..]),
    ] {
        let doc = json_report(&call(&f, args), "apply", 1, dry_run);
        issue_remedy(&doc, "publication_invalid");
    }
    probe.untouched();
    absent(&marker);
    absent(&f.tools.join("pi/current"));
    assert_eq!(snapshot(&f.sandbox.0), before);

    // 2. Asset destination path overlapping config/assets fails show, dry-run, and apply without probe.
    let f = fixture();
    let probe = Probe::new();
    let url = probe.url("http");
    let (marker, _) = privacy_fixture(&f, &url);
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['note']\n",
    );
    write(&f.config.join("assets/prompts/note.md"), "hello\n");
    let overlapping_data = f.config.join("assets/overlap-data");
    let local = fs::read_to_string(f.config.join("config.local.toml")).unwrap();
    let stripped: String = local
        .lines()
        .filter(|line| !line.trim_start().starts_with("data_dir"))
        .collect::<Vec<_>>()
        .join("\n");
    write(
        &f.config.join("config.local.toml"),
        format!("data_dir = '{}'\n{stripped}\n", overlapping_data.display()),
    );

    let before = snapshot(&f.sandbox.0);
    let show = json_report(&call(&f, &["show", PROFILE, "--json"]), "show", 1, false);
    let preview = json_report(
        &call(&f, &["apply", PROFILE, "--dry-run", "--json"]),
        "apply",
        1,
        true,
    );
    let apply = json_report(&call(&f, &["apply", PROFILE, "--json"]), "apply", 1, false);
    probe.untouched();
    absent(&marker);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(profile(&show, PROFILE)["config"], "invalid", "{show}");
    assert_eq!(profile(&show, PROFILE)["proxy"], "not_checked", "{show}");
    for doc in [&show, &preview, &apply] {
        let remedy = issue_remedy(doc, "config_invalid");
        assert_remedy_mentions(remedy, &["bin_dir", "config_dir", "separate path"]);
    }

    // 3. A sibling tool dir beside compiled asset generations is allowed consistently in show and apply.
    let f = fixture();
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['note']\n",
    );
    write(&f.config.join("assets/prompts/note.md"), "hello\n");
    let sibling_tools = f.data.join("compiled/assets").join(PROFILE).join("tools");
    let sibling_pi = sibling_tools.join("pi/current/bin/pi");
    write(&sibling_pi, "#!/bin/sh\nexit 0\n");
    fs::set_permissions(&sibling_pi, fs::Permissions::from_mode(0o700)).unwrap();
    write(
        &f.config.join("config.local.toml"),
        format!(
            "data_dir = '{}'\ntools_dir = '{}'\nbin_dir = '{}'\n[hosts.pi]\nexecutable = '{}'\n",
            f.data.display(),
            sibling_tools.display(),
            f.bin.display(),
            sibling_pi.display()
        ),
    );
    let show_ok = json_report(&call(&f, &["show", PROFILE, "--json"]), "show", 0, false);
    assert_eq!(profile(&show_ok, PROFILE)["config"], "valid", "{show_ok}");
    json_report(
        &call(&f, &["apply", PROFILE, "--dry-run", "--json"]),
        "apply",
        0,
        true,
    );
    json_report(&call(&f, &["apply", PROFILE, "--json"]), "apply", 0, false);
}

#[test]
fn list_scan_failure_omits_no_profiles_found() {
    let f = fixture();
    fs::remove_dir_all(f.config.join("profiles")).unwrap();
    write(&f.config.join("profiles"), "not a dir");
    let output = call(&f, &["show"]);
    failure(&output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stdout.contains("No Profiles found."), "{stdout}\n{stderr}");
    assert!(!stderr.contains("No Profiles found."), "{stdout}\n{stderr}");
}
