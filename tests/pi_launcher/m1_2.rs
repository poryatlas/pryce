#[path = "m1_2_interrupt.rs"]
mod interrupt;
#[path = "m1_5_recovery.rs"]
mod m1_5;

use super::*;
use serde_json::{Value, json};
use std::os::unix::fs::OpenOptionsExt;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

const PROFILE_LOCAL: &str = "profiles/pi-work.local.toml";
const OTHER: &str = "pi-other";
const OFFICE_KEY: &str = "fixture-office-secret-726";
const ROTATED_KEY: &str = "fixture-rotated-secret-827";
const LAB_KEY: &str = "fixture-lab-secret-968";
const AUTH_KEY: &str = "fixture-native-secret-235";
const NATIVE_ACCOUNT: &str = "[accounts.office]\nprovider = 'native-office'\nmode = 'native'\n";
const EXPLICIT_ACCOUNTS: &str = r#"
[accounts.office]
provider = "office-gateway"
protocol = "openai-completions"
base_url = "https://office.example.invalid/v1"
mode = "secret"
secret = "office-key"

[accounts.lab]
provider = "lab-gateway"
protocol = "openai-completions"
base_url = "https://lab.example.invalid/v1"
mode = "env"
key_env = "LAB_API_KEY"

[accounts.spare]
provider = "spare-gateway"
protocol = "openai-completions"
base_url = "https://spare.example.invalid/v1"
mode = "env"
key_env = "SPARE_API_KEY"
"#;

const PROBE_PI: &str = r#"#!/bin/sh
set -eu
if [ -n "${FIXTURE_KEY_VAR-}" ]; then
    IFS= read -r expected
    actual=$(/usr/bin/printenv "$FIXTURE_KEY_VAR")
    [ "$actual" = "$expected" ] || exit 91
    [ "${LAB_API_KEY+x}" != x ] || exit 92
    [ "${PRYCE_PI_KEY_CALLER+x}" != x ] || exit 93
fi
if [ -n "${FIXTURE_READY-}" ]; then
    printf 'ready\n' > "$FIXTURE_READY"
    IFS= read -r release
    [ "$release" = go ]
fi
printf '%s\000' "$PRYCE_PROFILE" "$PI_CODING_AGENT_DIR" "$(pwd -P)" \
    "EDITOR=${EDITOR-unset}" "PAGER=${PAGER-unset}" "TERM=${TERM-unset}" \
    "T3_MCP_TRANSPORT=${T3_MCP_TRANSPORT-unset}" "HTTP_PROXY=${HTTP_PROXY-unset}" \
    "https_proxy=${https_proxy-unset}" "NODE_USE_ENV_PROXY=${NODE_USE_ENV_PROXY-unset}" \
    'argv' "$@"
"#;

fn fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.init();
    executable(&fixture.tools.join(SELECTED_PI), PROBE_PI);
    fixture
}

fn management(fixture: &Fixture, args: &[&str]) -> Command {
    let mut command = fixture.sandbox.command(PRYCE);
    command.args(args).arg("--config-dir").arg(&fixture.config);
    command
}

fn project(fixture: &Fixture, args: &[&str], path: &Path) -> Output {
    run(management(fixture, args).arg("--project").arg(path))
}

fn launch(fixture: &Fixture, profile: &str, cwd: &Path) -> Command {
    let mut command = fixture.sandbox.command(fixture.bin.join(profile));
    command.current_dir(cwd);
    command
}

fn fields(output: &Output) -> Vec<&str> {
    success(output);
    assert!(output.stderr.is_empty(), "{output:?}");
    std::str::from_utf8(&output.stdout)
        .unwrap()
        .strip_suffix('\0')
        .unwrap()
        .split('\0')
        .collect()
}

fn assert_selection(
    output: &Output,
    fixture: &Fixture,
    profile: &str,
    cwd: &Path,
    provider: &str,
    model: &str,
    args: &[&str],
) {
    let fields = fields(output);
    let root = fixture.data.join("roots").join(profile);
    assert_eq!(
        &fields[..3],
        [profile, root.to_str().unwrap(), cwd.to_str().unwrap()]
    );
    let (_, argv) = fields.split_at(fields.iter().position(|field| *field == "argv").unwrap() + 1);
    let mut expected = vec!["--provider", provider, "--model", model];
    expected.extend_from_slice(args);
    assert_eq!(argv, expected);
}

fn assert_model(fixture: &Fixture, profile: &str, cwd: &Path, model: &str) {
    let output = run(&mut launch(fixture, profile, cwd));
    assert_selection(&output, fixture, profile, cwd, "native-office", model, &[]);
}

fn message(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_rejected(fixture: &Fixture, mut command: Command) -> String {
    let before = snapshot(&fixture.sandbox.0);
    let output = run(&mut command);
    failure(&output);
    assert_eq!(snapshot(&fixture.sandbox.0), before, "{command:?}");
    let diagnostic = message(&output);
    no_credentials(diagnostic.as_bytes());
    diagnostic
}

fn has_named_command(report: &str, action: &str) -> bool {
    let words = report
        .split_whitespace()
        .map(|word| word.trim_matches(['\'', '"', '`', '.', ',', ';']))
        .collect::<Vec<_>>();
    words.windows(2).any(|pair| pair == [action, PROFILE])
}

fn assert_model_recovery(f: &Fixture, models: &Path, error: &str) {
    assert!(
        error.contains(models.to_str().unwrap()) && error.contains("office-gateway"),
        "{error}"
    );
    assert!(error.contains(f.config.to_str().unwrap()), "{error}");
    assert!(
        has_named_command(error, "clean") && has_named_command(error, "apply"),
        "{error}"
    );
}

fn append(path: &Path, contents: &str) {
    let original = fs::read_to_string(path).unwrap_or_default();
    write(path, format!("{original}\n{contents}"));
}

fn model_catalog(models: &[&str]) -> String {
    models.iter().fold(String::new(), |mut catalog, name| {
        use std::fmt::Write as _;
        writeln!(
            catalog,
            "[models.{name}]\nid = 'pi-{name}'\naccount = 'office'"
        )
        .unwrap();
        catalog
    })
}

fn project_id(path: &Path) -> String {
    let hash = path
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

pub(super) fn overlay(fixture: &Fixture, profile: &str, cwd: &Path) -> PathBuf {
    fixture.data.join(format!(
        "compiled/projects/{}/{profile}/overlay.json",
        project_id(cwd)
    ))
}

#[test]
fn selector_precedence_and_provenance_across_all_six_layers() {
    let f = fixture();
    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    let cwd = f.sandbox.join("example project");
    fs::create_dir(&cwd).unwrap();
    let id = project_id(&cwd);
    let local_project = f.config.join(format!("projects/{id}.toml"));
    let steps = [
        (1, f.config.join("config.toml"), "common", "global-common"),
        (1, f.config.join("config.toml"), "hosts.pi", "global-host"),
        (
            2,
            f.config.join("config.local.toml"),
            "common",
            "machine-common",
        ),
        (
            2,
            f.config.join("config.local.toml"),
            "hosts.pi",
            "machine-host",
        ),
        (3, f.config.join(PROFILE_TOML), "settings", "profile-base"),
        (4, f.config.join(PROFILE_LOCAL), "settings", "profile-local"),
        (5, cwd.join(".pryce.toml"), "common", "project-common"),
        (5, cwd.join(".pryce.toml"), "hosts.pi", "project-host"),
        (
            5,
            cwd.join(".pryce.toml"),
            "profiles.pi-work",
            "project-profile",
        ),
        (6, local_project.clone(), "common", "checkout-common"),
        (6, local_project.clone(), "hosts.pi", "checkout-host"),
        (6, local_project, "profiles.pi-work", "checkout-profile"),
    ];
    let aliases = steps.iter().map(|step| step.3).collect::<Vec<_>>();
    write(&f.config.join("config.toml"), model_catalog(&aliases));

    for (layer, source, selector, alias) in steps {
        let selection = format!("[{selector}]\nmodel = '{alias}'\n");
        if alias == aliases[0] {
            append(&source, &format!("{selection}models = {aliases:?}\n"));
        } else {
            append(&source, &selection);
        }

        let before = snapshot(&f.sandbox.0);
        let report = if layer < 5 {
            f.manage(&["show", PROFILE])
        } else {
            project(&f, &["show", PROFILE], &cwd)
        };
        success(&report);
        assert_eq!(snapshot(&f.sandbox.0), before);
        let report = message(&report);
        let source_name = source.file_name().unwrap().to_str().unwrap();
        let layer_name = format!("L{layer}");
        let lines = report.lines().collect::<Vec<_>>();
        assert!(
            lines.windows(2).any(|pair| {
                pair.iter().any(|line| line.contains(alias))
                    && pair
                        .iter()
                        .any(|line| line.contains(source_name) || line.contains(&layer_name))
            }),
            "missing provenance for {alias} from {source_name}: {report}"
        );

        let applied = if layer < 5 {
            f.manage(&["apply", PROFILE])
        } else {
            project(&f, &["apply", PROFILE], &cwd)
        };
        success(&applied);
        assert_model(&f, PROFILE, &cwd, &format!("pi-{alias}"));
    }
    absent(&f.data.join(ROOT).join("models.json"));
}

#[test]
fn profile_env_overrides_the_shared_example_and_keeps_transport() {
    let f = fixture();
    f.configured(&format!(
        "{LOCAL_TOML}[env]\nEDITOR = 'vim'\nPAGER = 'less'\n"
    ));
    write(
        &f.config.join(PROFILE_LOCAL),
        "unset_env = ['PAGER']\n[env]\nEDITOR = 'nvim'\n",
    );
    success(&f.manage(&["init", OTHER, "--host", "pi"]));
    for (profile, editor, pager) in [(PROFILE, "nvim", "unset"), (OTHER, "vim", "less")] {
        success(&f.manage(&["apply", profile]));
        let output = run(launch(&f, profile, &f.sandbox.0).envs([
            ("EDITOR", "inherited"),
            ("PAGER", "inherited"),
            ("TERM", "xterm-256color"),
            ("T3_MCP_TRANSPORT", "stdio"),
            ("HTTP_PROXY", "http://proxy.example.invalid:8080"),
            ("https_proxy", "http://proxy.example.invalid:8081"),
            ("NODE_USE_ENV_PROXY", "1"),
        ]));
        assert_eq!(
            &fields(&output)[3..],
            [
                &format!("EDITOR={editor}"),
                &format!("PAGER={pager}"),
                "TERM=xterm-256color",
                "T3_MCP_TRANSPORT=stdio",
                "HTTP_PROXY=http://proxy.example.invalid:8080",
                "https_proxy=http://proxy.example.invalid:8081",
                "NODE_USE_ENV_PROXY=1",
                "argv",
            ]
        );
    }
}

#[test]
fn reserved_environment_and_out_of_scope_projects_fail_without_writes() {
    let f = fixture();
    for source in ["config.local.toml", PROFILE_LOCAL] {
        let path = f.config.join(source);
        let prefix = if source == PROFILE_LOCAL {
            ""
        } else {
            LOCAL_TOML
        };
        for name in [
            "PATH",
            "OPENAI_API_KEY",
            "PI_CODING_AGENT_DIR",
            "PRYCE_CONFIG_DIR",
            "T3_MCP_TRANSPORT",
            "HTTPS_PROXY",
            "NODE_USE_ENV_PROXY",
        ] {
            for line in [
                format!("[env]\n{name} = '{PRIVATE_FIXTURE_VALUE}'\n"),
                format!("unset_env = ['{name}']\n"),
            ] {
                write(&path, format!("{prefix}{line}"));
                assert_rejected(&f, management(&f, &["apply", PROFILE]));
            }
        }
        write(
            &path,
            format!("{prefix}unset_env = ['EDITOR']\n[env]\nEDITOR = 'vim'\n"),
        );
        assert_rejected(&f, management(&f, &["apply", PROFILE]));
        write(&path, prefix);
    }

    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\nmodels = ['work', 'review']\n",
    );
    success(&run(
        management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY)
    ));
    let cwd = f.sandbox.join("bounded project");
    fs::create_dir(&cwd).unwrap();
    for path in [
        cwd.join(".pryce.toml"),
        f.config.join(format!("projects/{}.toml", project_id(&cwd))),
    ] {
        for toml in [
            "[profiles.pi-work]\nmodel = 'review'\n", // Enabled, but another account.
            "[profiles.pi-work]\nmodel = 'fast'\n",   // Same account, but disabled.
            "[profiles.pi-work]\nmodels = ['work']\n",
            "[models.added]\nid = 'arbitrary'\naccount = 'office'\n",
            "[accounts.office]\nsecret = 'another-key'\n",
            "[env]\nEDITOR = 'arbitrary'\n",
            "[hosts.pi]\nexecutable = 'arbitrary'\n",
            "[common]\nbase_url = 'https://example.invalid'\n",
        ] {
            write(&path, toml);
            for operation in ["show", "apply"] {
                let mut command = management(&f, &[operation, PROFILE]);
                command
                    .env("LAB_API_KEY", LAB_KEY)
                    .arg("--project")
                    .arg(&cwd);
                assert_rejected(&f, command);
            }
        }
        fs::remove_file(path).unwrap();
    }
}

fn configure_explicit(f: &Fixture) {
    let catalog = model_catalog(&["work", "fast"]);
    write(
        &f.config.join("config.toml"),
        format!(
            "{catalog}[models.review]\nid = 'pi-review'\naccount = 'lab'\n\
                 [models.spare]\nid = 'pi-spare'\naccount = 'spare'\n"
        ),
    );
    f.configured(&format!("{LOCAL_TOML}{EXPLICIT_ACCOUNTS}"));
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\nmodels = ['work', 'fast', 'review']\n",
    );
}

fn private_store(f: &Fixture, key: &str) -> PathBuf {
    let path = f.config.join("secrets.toml");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    writeln!(file, "office-key = '{key}'").unwrap();
    path
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn write_json(path: &Path, value: &Value) {
    write(path, serde_json::to_vec_pretty(value).unwrap());
}

fn no_credentials(bytes: &[u8]) {
    for key in [
        OFFICE_KEY,
        ROTATED_KEY,
        LAB_KEY,
        AUTH_KEY,
        PRIVATE_FIXTURE_VALUE,
    ] {
        assert!(
            !bytes
                .windows(key.len())
                .any(|window| window == key.as_bytes()),
            "a synthetic credential escaped"
        );
    }
}

fn check_published_credentials(f: &Fixture) {
    for path in [
        f.data.join("compiled"),
        f.data.join("profiles"),
        f.bin.clone(),
    ] {
        for entry in snapshot(&path).values() {
            no_credentials(&entry.contents);
        }
    }
    no_credentials(&fs::read(f.data.join(ROOT).join("models.json")).unwrap());
}

fn check_key(f: &Fixture, reference: &str, key: &str, lab_available: bool) {
    let mut command = launch(f, PROFILE, &f.sandbox.0);
    command
        .env("FIXTURE_KEY_VAR", reference)
        .env(reference, "inherited-stale-value")
        .env("PRYCE_PI_KEY_CALLER", "inherited-stale-value");
    if lab_available {
        command.env("LAB_API_KEY", LAB_KEY);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{key}").unwrap();
    let output = child.wait_with_output().unwrap();
    no_credentials(&output.stdout);
    no_credentials(&output.stderr);
    assert_selection(
        &output,
        f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-work",
        &[],
    );
}

#[test]
fn required_private_secret_optional_env_and_unused_account_are_distinct() {
    let f = fixture();
    configure_explicit(&f);
    let apply = || management(&f, &["apply", PROFILE]);
    let error = assert_rejected(&f, apply());
    assert!(error.contains("office"), "{error}");
    let store = private_store(&f, OFFICE_KEY);
    assert_eq!(fs::metadata(&store).unwrap().mode() & 0o777, 0o600);

    fs::set_permissions(&store, fs::Permissions::from_mode(0o644)).unwrap();
    assert_rejected(&f, apply());
    fs::set_permissions(&store, fs::Permissions::from_mode(0o600)).unwrap();
    let saved = store.with_extension("private");
    fs::rename(&store, &saved).unwrap();
    symlink(&saved, &store).unwrap();
    assert_rejected(&f, apply());
    fs::remove_file(&store).unwrap();
    fs::rename(saved, &store).unwrap();

    for args in [
        &["show", PROFILE][..],
        &["apply", PROFILE, "--dry-run"],
        &["apply", PROFILE],
    ] {
        let output = f.manage(args);
        no_credentials(&output.stdout);
        no_credentials(&output.stderr);
        success(&output);
        let report = message(&output);
        assert!(
            report.lines().any(|line| {
                let line = line.to_ascii_lowercase();
                (line.contains("lab") || line.contains("review"))
                    && ["missing", "unavailable", "omit", "skipp"]
                        .iter()
                        .any(|status| line.contains(status))
            }),
            "{report}"
        );
    }

    let models = f.data.join(ROOT).join("models.json");
    let model_config = read_json(&models);
    let providers = model_config["providers"].as_object().unwrap();
    assert_eq!(providers.keys().collect::<Vec<_>>(), ["office-gateway"]);
    let office = providers["office-gateway"]["apiKey"]
        .as_str()
        .unwrap()
        .strip_prefix('$')
        .unwrap();
    assert!(office.starts_with("PRYCE_PI_KEY_"), "{office}");
    check_key(&f, office, OFFICE_KEY, false);
    private_store(&f, ROTATED_KEY);
    let before = snapshot(&f.sandbox.0);
    check_key(&f, office, ROTATED_KEY, false);
    success(&run(&mut apply()));
    assert_eq!(snapshot(&f.sandbox.0), before);

    let output = run(apply().env("LAB_API_KEY", LAB_KEY));
    no_credentials(&output.stdout);
    no_credentials(&output.stderr);
    success(&output);
    let model_config = read_json(&models);
    let providers = model_config["providers"].as_object().unwrap();
    assert_eq!(
        providers.keys().collect::<Vec<_>>(),
        ["lab-gateway", "office-gateway"]
    );
    assert_eq!(providers["office-gateway"]["apiKey"], format!("${office}"));
    let lab = providers["lab-gateway"]["apiKey"]
        .as_str()
        .unwrap()
        .strip_prefix('$')
        .unwrap();
    assert!(lab.starts_with("PRYCE_PI_KEY_"), "{lab}");
    assert_ne!(office, lab);
    check_key(&f, lab, LAB_KEY, true);
    check_published_credentials(&f);

    let error = assert_rejected(&f, launch(&f, PROFILE, &f.sandbox.0));
    assert!(error.contains("apply"), "{error}");
    success(&run(&mut apply()));
    check_key(&f, office, ROTATED_KEY, false);

    fs::remove_file(store).unwrap();
    assert_rejected(&f, launch(&f, PROFILE, &f.sandbox.0));
    check_published_credentials(&f);
}

#[test]
fn list_cannot_call_a_publication_outdated_from_an_unchecked_optional_account() {
    use crate::m1_3::{assert_unread, watch_reads};

    let f = fixture();
    configure_explicit(&f);
    let store = private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let models = root.join("models.json");
    assert!(read_json(&models)["providers"].get("lab-gateway").is_none());
    let before = snapshot(&f.sandbox.0);
    let watched = watch_reads(&[store, root.join("auth.json"), models]);
    let output = f.manage(&["show", "--json"]);
    assert_unread(&watched);
    let report = json_report(&output, "list", 0, false);
    let row = &report["profiles"][0];
    assert_eq!(row["name"], PROFILE, "{report}");
    assert_eq!(row["config"], "valid", "{report}");
    assert_eq!(row["applied"], "unknown", "{report}");
    assert_eq!(row["credentials"], "not_checked", "{report}");
    assert!(
        report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .all(|issue| issue["code"] != "publication_outdated"),
        "{report}"
    );
    no_credentials(&output.stdout);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn clean_leaves_an_idle_account_optional_when_its_credential_is_missing() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&run(
        management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY)
    ));
    let models = f.data.join(ROOT).join("models.json");
    assert!(read_json(&models)["providers"].get("lab-gateway").is_some());
    let show = || f.manage(&["show", PROFILE, "--json"]);
    let output = show();
    let report = json_report(&output, "show", 1, false);
    assert_eq!(report["profiles"][0]["applied"], "current", "{report}");
    assert_eq!(
        report["profiles"][0]["credentials"], "unavailable",
        "{report}"
    );

    success(&f.manage(&["clean", PROFILE]));
    let before = snapshot(&f.sandbox.0);
    let output = show();
    let report = json_report(&output, "show", 0, false);
    let row = &report["profiles"][0];
    assert_eq!(row["config"], "valid", "{report}");
    assert_eq!(row["applied"], "missing", "{report}");
    assert_eq!(row["credentials"], "ready", "{report}");
    no_credentials(&output.stdout);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn native_auth_conflicts_and_provider_drift_preserve_user_state() {
    let f = fixture();
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let auth = root.join("auth.json");
    let models = root.join("models.json");
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);

    let unrelated_auth = json!({"user-account": {"type": "api_key", "key": AUTH_KEY}});
    let mut conflicting_auth = unrelated_auth.clone();
    conflicting_auth["office-gateway"] = json!({"type": "api_key", "key": AUTH_KEY});
    write_json(&auth, &conflicting_auth);
    let error = assert_rejected(&f, management(&f, &["apply", PROFILE]));
    assert!(error.contains("office-gateway"), "{error}");
    absent(&models);

    write_json(&auth, &unrelated_auth);
    write(&models, "{malformed");
    assert_rejected(&f, management(&f, &["apply", PROFILE]));

    let unrelated_models = json!({
        "providers": {
            "user-provider": {
                "baseUrl": "https://user.example.invalid/v1",
                "api": "openai-completions",
                "models": [{"id": "my-model", "name": "My model"}]
            }
        },
        "userMetadata": {"favorite": "my-model"}
    });
    for name in ["office-gateway", "OFFICE-Gateway"] {
        let mut collision = unrelated_models.clone();
        collision["providers"][name] = collision["providers"]["user-provider"].clone();
        write_json(&models, &collision);
        for args in [
            &["show", PROFILE][..],
            &["apply", PROFILE],
            &["apply", PROFILE, "--dry-run"],
        ] {
            let error = assert_rejected(&f, management(&f, args));
            let lower = error.to_ascii_lowercase();
            assert!(
                error.contains(models.to_str().unwrap()) && lower.contains("office-gateway"),
                "{error}"
            );
            assert!(lower.contains("choose") && lower.contains("id"), "{error}");
        }
    }

    write(&models, " \n\t");
    let before = snapshot(&root);
    success(&f.manage(&["apply", PROFILE]));
    let mut merged = read_json(&models);
    merged["providers"]["user-provider"] = unrelated_models["providers"]["user-provider"].clone();
    merged["userMetadata"] = unrelated_models["userMetadata"].clone();
    write_json(&models, &merged);
    write(
        &f.config.join(PROFILE_LOCAL),
        "[settings]\nmodels = { remove = ['fast'], add = ['work'] }\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let published = read_json(&models);
    assert_eq!(
        published["providers"]["office-gateway"]["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|model| model["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["pi-work"]
    );
    assert_eq!(
        published["providers"]["user-provider"],
        unrelated_models["providers"]["user-provider"]
    );
    assert_eq!(published["userMetadata"], unrelated_models["userMetadata"]);
    let after = snapshot(&root);
    for native in ["auth.json", "settings.json", "sessions/session.jsonl"] {
        assert_eq!(after[Path::new(native)], before[Path::new(native)]);
    }
    check_published_credentials(&f);

    let mut duplicate = published.clone();
    duplicate["providers"]["OFFICE-Gateway"] =
        unrelated_models["providers"]["user-provider"].clone();
    write_json(&models, &duplicate);
    let error = assert_rejected(&f, launch(&f, PROFILE, &f.sandbox.0));
    let lower = error.to_ascii_lowercase();
    assert!(
        error.contains(models.to_str().unwrap()) && lower.contains("office-gateway"),
        "{error}"
    );
    assert!(lower.contains("choose") && lower.contains("id"), "{error}");
    write_json(&models, &published);

    write_json(&auth, &conflicting_auth);
    let error = assert_rejected(&f, launch(&f, PROFILE, &f.sandbox.0));
    assert!(error.contains("office-gateway"), "{error}");
    write_json(&auth, &unrelated_auth);

    let mut changed = published;
    changed["providers"]["user-provider"]["models"][0]["name"] = json!("Renamed by user");
    write_json(&models, &changed);
    let before = snapshot(&f.sandbox.0);
    success(&f.manage(&["apply", PROFILE]));
    assert_eq!(snapshot(&f.sandbox.0), before);

    let private_url = "https://changed.example.invalid/v1";
    changed["providers"]["office-gateway"]["baseUrl"] = json!(private_url);
    write_json(&models, &changed);
    let check_edit_error = |command| {
        let error = assert_rejected(&f, command);
        assert_model_recovery(&f, &models, &error);
        assert!(!error.contains(private_url), "{error}");
        let lower = error.to_ascii_lowercase();
        assert!(
            ["save", "backup", "back up", "copy", "preserve", "keep"]
                .iter()
                .any(|action| lower.contains(action))
                && lower.contains("move"),
            "{error}"
        );
    };
    for command in [
        launch(&f, PROFILE, &f.sandbox.0),
        management(&f, &["show", PROFILE]),
        management(&f, &["apply", PROFILE]),
        management(&f, &["apply", PROFILE, "--dry-run"]),
    ] {
        check_edit_error(command);
    }
    let native_before = snapshot(&root);
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), native_before);
    check_edit_error(management(&f, &["apply", PROFILE]));
}

#[test]
fn managed_options_reject_identity_conflicts_before_the_double_dash() {
    let f = fixture();
    let passthrough = [
        "--mode",
        "rpc",
        "--no-session",
        "--",
        "--agent-dir",
        "--model=x",
        "--api-key=y",
    ];
    success(&f.manage(&["apply", PROFILE]));
    let mut conflicting_native = launch(&f, PROFILE, &f.sandbox.0);
    conflicting_native.arg("--agent-dir=somewhere");
    assert_rejected(&f, conflicting_native);
    let output = run(launch(&f, PROFILE, &f.sandbox.0).args(["--model", "native-default"]));
    assert!(fields(&output).ends_with(&["argv", "--model", "native-default"]));

    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    for option in [
        "--agent-dir",
        "--provider",
        "--model",
        "--models",
        "--api-key",
    ] {
        for args in [
            vec![option.to_owned(), PRIVATE_FIXTURE_VALUE.to_owned()],
            vec![format!("{option}={PRIVATE_FIXTURE_VALUE}")],
        ] {
            let mut command = launch(&f, PROFILE, &f.sandbox.0);
            command.args(args);
            let error = assert_rejected(&f, command);
            assert!(error.contains(option), "{error}");
        }
    }
    let output = run(launch(&f, PROFILE, &f.sandbox.0).args(passthrough));
    assert_selection(
        &output,
        &f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-work",
        &passthrough,
    );
}

fn waiting_launch(f: &Fixture, cwd: &Path, ready: &Path) -> Child {
    launch(f, PROFILE, cwd)
        .env("FIXTURE_READY", ready)
        .args(["--mode", "rpc", "--no-session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn finish_launch(mut child: Child) -> Output {
    child.stdin.take().unwrap().write_all(b"go\n").unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn concurrent_projects_inherit_the_nearest_current_registration_and_clean_exactly() {
    let f = fixture();
    let aliases = ["work", "fast", "deep", "changed"];
    write(
        &f.config.join("config.toml"),
        format!(
            "{}[common]\nmodel = 'work'\nmodels = {aliases:?}\n",
            model_catalog(&aliases)
        ),
    );
    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    success(&f.manage(&["init", OTHER, "--host", "pi"]));
    for profile in [PROFILE, OTHER] {
        success(&f.manage(&["apply", profile]));
    }
    let root = native_state(&f.data);
    let other_root = f.data.join("roots").join(OTHER);
    write(
        &other_root.join("sessions/other.jsonl"),
        "other profile history\n",
    );

    let a = f.sandbox.join("project");
    let b = a.join("nested");
    let deep = b.join("subdirectory");
    let sibling = f.sandbox.join("project-sibling");
    let unregistered = f.sandbox.join("independent project");
    fs::create_dir_all(&deep).unwrap();
    fs::create_dir(&sibling).unwrap();
    write(&a.join(".pryce.toml"), "[common]\nmodel = 'fast'\n");
    write(
        &b.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'deep'\n",
    );
    // An invalid file would fail if launch tried to resolve unregistered sources.
    write(&unregistered.join(".pryce.toml"), "[not TOML");

    let before = snapshot(&f.sandbox.0);
    let mut show = management(&f, &["show", PROFILE]);
    let output = run(show.current_dir(&b).args(["--project", "."]));
    success(&output);
    let report = message(&output);
    assert!(
        report.contains(&format!("Project ID: {}", project_id(&b))),
        "{report}"
    );
    assert!(report.contains(b.to_str().unwrap()), "{report}");
    assert!(
        report.contains(".pryce.toml") || report.contains("L5"),
        "{report}"
    );
    success(&project(&f, &["apply", PROFILE, "--dry-run"], &b));
    assert_eq!(snapshot(&f.sandbox.0), before);

    success(&project(&f, &["apply", PROFILE], &a));
    assert_model(&f, PROFILE, &deep, "pi-fast");
    assert_model(&f, PROFILE, &sibling, "pi-work");
    assert_model(&f, PROFILE, &unregistered, "pi-work");
    success(&project(&f, &["apply", PROFILE], &b));
    success(&project(&f, &["apply", OTHER], &a));
    let b_overlay = overlay(&f, PROFILE, &b);
    let a_overlay = overlay(&f, PROFILE, &a);
    let other_overlay = overlay(&f, OTHER, &a);
    assert!(b_overlay.is_file());
    assert!(a_overlay.is_file());
    assert!(other_overlay.is_file());
    assert_model(&f, PROFILE, &deep, "pi-deep");
    assert_model(&f, OTHER, &deep, "pi-fast");

    let before = snapshot(&f.sandbox.0);
    success(&project(&f, &["clean", PROFILE, "--dry-run"], &b));
    success(&f.manage(&["apply", PROFILE]));
    success(&project(&f, &["apply", PROFILE], &b));
    assert_eq!(snapshot(&f.sandbox.0), before);

    let before_launches = snapshot(&f.data);
    let ready_a = f.sandbox.join("host-a-ready");
    let ready_b = f.sandbox.join("host-b-ready");
    let mut process_a = waiting_launch(&f, &a, &ready_a);
    let mut process_b = waiting_launch(&f, &deep, &ready_b);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready_a.exists() || !ready_b.exists() {
        assert!(
            process_a.try_wait().unwrap().is_none(),
            "A exited before the rendezvous"
        );
        assert!(
            process_b.try_wait().unwrap().is_none(),
            "B exited before the rendezvous"
        );
        assert!(
            Instant::now() < deadline,
            "both fake Pi processes must reach their stdin barriers"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(snapshot(&f.data), before_launches);
    let rpc = ["--mode", "rpc", "--no-session"];
    assert_selection(
        &finish_launch(process_a),
        &f,
        PROFILE,
        &a,
        "native-office",
        "pi-fast",
        &rpc,
    );
    assert_selection(
        &finish_launch(process_b),
        &f,
        PROFILE,
        &deep,
        "native-office",
        "pi-deep",
        &rpc,
    );
    assert_eq!(snapshot(&f.data), before_launches);

    let saved_overlay = f.sandbox.join("saved overlay");
    fs::rename(&b_overlay, &saved_overlay).unwrap();
    let error = assert_rejected(&f, launch(&f, PROFILE, &deep));
    assert!(
        error.contains("apply") && error.contains("--project"),
        "{error}"
    );
    assert_model(&f, PROFILE, &a, "pi-fast");
    fs::rename(saved_overlay, &b_overlay).unwrap();

    write(
        &f.config.join(PROFILE_LOCAL),
        "[settings]\nmodel = 'changed'\n",
    );
    assert_model(&f, PROFILE, &deep, "pi-deep");
    success(&f.manage(&["apply", PROFILE]));
    assert_model(&f, PROFILE, &sibling, "pi-changed");
    let error = assert_rejected(&f, launch(&f, PROFILE, &deep));
    assert!(
        error.contains("apply") && error.contains("--project"),
        "{error}"
    );

    success(&project(&f, &["apply", PROFILE], &a));
    assert_model(&f, PROFILE, &a, "pi-fast");
    let error = assert_rejected(&f, launch(&f, PROFILE, &deep));
    assert!(
        error.contains("apply") && error.contains("--project"),
        "{error}"
    );
    success(&project(&f, &["apply", PROFILE], &b));
    assert_model(&f, PROFILE, &deep, "pi-deep");
    assert_model(&f, OTHER, &deep, "pi-fast");

    let before = snapshot(&f.sandbox.0);
    // A descendant matched during launch must not count as an exact clean target.
    project(&f, &["clean", PROFILE], &deep);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let moved = f.sandbox.join("moved project");
    fs::rename(&b, &moved).unwrap();
    assert_model(&f, PROFILE, &moved, "pi-changed");
    success(&project(&f, &["clean", PROFILE], &b));
    absent(&b_overlay);
    assert!(a_overlay.is_file());
    fs::create_dir_all(&deep).unwrap();
    assert_model(&f, PROFILE, &deep, "pi-fast");

    let root_before = snapshot(&root);
    let other_before = snapshot(&other_root);
    let other_compiled = f.data.join("compiled/profiles").join(OTHER);
    let other_compiled_before = snapshot(&other_compiled);
    let other_overlay_before = snapshot(&other_overlay);
    success(&f.manage(&["clean", PROFILE]));
    absent(&f.entry());
    absent(&a_overlay);
    assert!(f.data.join(OWNER).is_file());
    assert_eq!(snapshot(&root), root_before);
    assert_eq!(snapshot(&other_root), other_before);
    assert_eq!(snapshot(&other_compiled), other_compiled_before);
    assert_eq!(snapshot(&other_overlay), other_overlay_before);
    assert_model(&f, OTHER, &deep, "pi-fast");
}

#[test]
fn foreign_config_cannot_inspect_native_credentials_before_or_after_clean() {
    let owner = fixture();
    success(&owner.manage(&["apply", PROFILE]));
    let root = native_state(&owner.data);
    write_json(
        &root.join("auth.json"),
        &json!({"office-gateway": {"type": "api_key", "key": AUTH_KEY}}),
    );

    let claimant = fixture();
    configure_explicit(&claimant);
    private_store(&claimant, OFFICE_KEY);
    claimant.configured(&format!(
        "data_dir = {:?}\ntools_dir = '../installed tools'\nbin_dir = '../launch bin'\n{EXPLICIT_ACCOUNTS}",
        owner.data.to_str().unwrap()
    ));

    let native_before = snapshot(&root);
    let claimant_before = snapshot(&claimant.sandbox.0);
    for after_clean in [false, true] {
        if after_clean {
            success(&owner.manage(&["clean", PROFILE]));
            assert_eq!(snapshot(&root), native_before);
        }
        for args in [
            &["show", PROFILE][..],
            &["apply", PROFILE],
            &["apply", PROFILE, "--dry-run"],
        ] {
            let error = assert_rejected(&owner, management(&claimant, args)).to_ascii_lowercase();
            let context = format!("{args:?}, after clean = {after_clean}: {error}");
            for private in ["office-gateway", "native pi credential", "auth.json"] {
                assert!(!error.contains(private), "{context}");
            }
            assert!(
                error.contains("config")
                    && ["owned by", "ownership", "belongs to", "already owns"]
                        .iter()
                        .any(|phrase| error.contains(phrase)),
                "{context}"
            );
            assert_eq!(snapshot(&claimant.sandbox.0), claimant_before);
        }
    }
}

#[test]
fn omitted_route_checks_auth_and_claims_provider_only_when_ready() {
    let f = fixture();
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let auth = root.join("auth.json");
    let conflict = json!({"lab-gateway": {"type": "api_key", "key": AUTH_KEY}});
    write_json(&auth, &conflict);
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);

    let models = root.join("models.json");
    success(&f.manage(&["apply", PROFILE]));
    let providers = read_json(&models);
    assert!(providers["providers"].get("lab-gateway").is_none());
    assert_eq!(read_json(&auth), conflict);
    let office = providers["providers"]["office-gateway"]["apiKey"]
        .as_str()
        .unwrap()
        .strip_prefix('$')
        .unwrap();
    check_key(&f, office, OFFICE_KEY, true);

    let local = f.config.join("config.local.toml");
    let old_source = fs::read_to_string(&local).unwrap();
    let corrected_endpoint = "https://corrected.example.invalid/v1";
    let corrected = old_source.replace("https://lab.example.invalid/v1", corrected_endpoint);
    write(&local, &corrected);
    success(&f.manage(&["apply", PROFILE]));
    assert!(read_json(&models)["providers"].get("lab-gateway").is_none());

    let ready = || {
        let mut command = management(&f, &["apply", PROFILE]);
        command.env("LAB_API_KEY", LAB_KEY);
        command
    };
    let error = assert_rejected(&f, ready());
    assert!(error.contains("lab-gateway"), "{error}");
    assert_eq!(read_json(&auth), conflict);
    write_json(&auth, &json!({}));
    success(&run(&mut ready()));
    let published = read_json(&models);
    assert_eq!(
        published["providers"]["lab-gateway"]["baseUrl"],
        corrected_endpoint
    );
    let lab = published["providers"]["lab-gateway"]["apiKey"]
        .as_str()
        .unwrap()
        .strip_prefix('$')
        .unwrap();
    check_key(&f, lab, LAB_KEY, true);

    // The same ID now has a delivery history, even after its route is omitted again.
    success(&f.manage(&["apply", PROFILE]));
    success(&f.manage(&["clean", PROFILE]));
    write(&local, old_source);
    assert_rejected(&f, ready());
}

#[test]
fn missing_managed_row_can_be_repaired_after_clean() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let models = root.join("models.json");
    let published = read_json(&models);
    let mut missing = published.clone();
    missing["providers"]
        .as_object_mut()
        .unwrap()
        .remove("office-gateway");
    missing["providers"]["user-row"] = json!({"models": [{"id": "mine"}]});
    missing["userMetadata"] = json!(["user", "data"]);
    write_json(&models, &missing);

    for command in [
        launch(&f, PROFILE, &f.sandbox.0),
        management(&f, &["show", PROFILE]),
        management(&f, &["apply", PROFILE]),
        management(&f, &["apply", PROFILE, "--dry-run"]),
    ] {
        let error = assert_rejected(&f, command);
        assert_model_recovery(&f, &models, &error);
    }
    let native_before = snapshot(&root);
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), native_before);
    success(&f.manage(&["apply", PROFILE]));
    missing["providers"]["office-gateway"] = published["providers"]["office-gateway"].clone();
    assert_eq!(read_json(&models), missing);
    let output = run(&mut launch(&f, PROFILE, &f.sandbox.0));
    assert_selection(
        &output,
        &f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-work",
        &[],
    );
}

#[test]
fn user_replacement_identical_to_a_revoked_route_is_not_adopted() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let models = f.data.join(ROOT).join("models.json");
    let old = read_json(&models);
    write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
    success(&f.manage(&["apply", PROFILE]));
    assert!(
        read_json(&models)["providers"]
            .get("office-gateway")
            .is_none()
    );

    write_json(&models, &old);
    configure_explicit(&f);
    let error = assert_rejected(&f, management(&f, &["apply", PROFILE]));
    assert!(
        error.contains(models.to_str().unwrap()) && error.contains("office-gateway"),
        "{error}"
    );
    assert_eq!(read_json(&models), old);
}

fn fail_during_launcher_staging(f: &Fixture) {
    let local = f.config.join("config.local.toml");
    let source = fs::read_to_string(&local).unwrap();
    // Preflight can inspect a missing parent. Staging creates it but the next
    // component exceeds Linux's filename limit, including when tests run as root.
    let parent = "staging parent";
    let overlong = format!("{parent}/{}", "x".repeat(300));
    write(&local, source.replace("launch bin", &overlong));
    let failed = f.manage(&["apply", PROFILE]);
    let error = message(&failed);
    assert!(
        !failed.status.success() && error.contains("launcher"),
        "{error}"
    );
    absent(&f.entry());
    if f.sandbox.join(parent).exists() {
        fs::remove_dir(f.sandbox.join(parent)).unwrap();
    }
    write(&local, &source);
    success(&f.manage(&["clean", PROFILE]));
}

#[test]
fn first_staging_failure_does_not_claim_an_undelivered_provider() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    fail_during_launcher_staging(&f);
    let models = f.data.join(ROOT).join("models.json");
    absent(&models);

    let local = f.config.join("config.local.toml");
    let corrected = EXPLICIT_ACCOUNTS.replace(
        "https://office.example.invalid/v1",
        "https://corrected.example.invalid/v1",
    );
    write(&local, format!("{LOCAL_TOML}{corrected}"));
    success(&f.manage(&["apply", PROFILE]));
    assert_eq!(
        read_json(&models)["providers"]["office-gateway"]["baseUrl"],
        "https://corrected.example.invalid/v1"
    );
}

#[test]
fn failed_native_republish_keeps_track_of_the_actual_old_rows() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let models = root.join("models.json");
    let mut published = read_json(&models);
    published["providers"]["user-row"] = json!({"models": [{"id": "mine"}]});
    write_json(&models, &published);
    success(&f.manage(&["clean", PROFILE]));

    write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
    let native_before = snapshot(&root);
    fail_during_launcher_staging(&f);
    assert_eq!(snapshot(&root), native_before);
    success(&f.manage(&["apply", PROFILE]));
    let native = read_json(&models);
    assert!(
        native["providers"].get("office-gateway").is_none(),
        "{native}"
    );
    assert_eq!(
        native["providers"]["user-row"],
        published["providers"]["user-row"]
    );

    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fast'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    assert_eq!(
        read_json(&models)["providers"]["office-gateway"]["models"],
        json!([{"id": "pi-fast"}])
    );
}

#[test]
fn interruption_after_replacement_keeps_delivered_provider_identity() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let models = root.join("models.json");
    let prior = v1_owner(&f);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fast'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let delivered = read_json(&models);
    assert_eq!(
        delivered["providers"]["office-gateway"]["models"],
        json!([{"id": "pi-fast"}])
    );

    // Keep the actual newly published row and its inode while simulating
    // interrupted publication of the launcher, as in the M1.1 fixture.
    write_json(
        &f.data.join(OWNER),
        &interrupt::interrupted_owner(&f, &prior),
    );
    fs::remove_file(f.bin.join(LOCATOR)).unwrap();
    assert_rejected(&f, launch(&f, PROFILE, &f.sandbox.0));
    let native_before = snapshot(&root);
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), native_before);
    success(&f.manage(&["apply", PROFILE]));

    // Removing the delivered row and cleaning must not release the provider ID.
    let mut removed = delivered;
    removed["providers"]
        .as_object_mut()
        .unwrap()
        .remove("office-gateway");
    write_json(&models, &removed);
    success(&f.manage(&["clean", PROFILE]));
    let changed = EXPLICIT_ACCOUNTS.replace(
        "https://office.example.invalid/v1",
        "https://different.example.invalid/v1",
    );
    f.configured(&format!("{LOCAL_TOML}{changed}"));
    let error = assert_rejected(&f, management(&f, &["apply", PROFILE]));
    assert!(
        error.contains("binding") || error.contains("identity"),
        "{error}"
    );
}

#[test]
fn secret_store_rejects_fifo_without_waiting_for_a_writer() {
    let f = fixture();
    configure_explicit(&f);
    let store = f.config.join("secrets.toml");
    success(&run(f
        .sandbox
        .command("/usr/bin/mkfifo")
        .arg("-m")
        .arg("600")
        .arg(&store)));
    let mut child = management(&f, &["apply", PROFILE])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("secrets.toml FIFO blocked apply");
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    failure(&output);
    let error = message(&output);
    assert!(error.contains("secrets.toml"), "{error}");
    absent(&f.entry());
    fs::remove_file(store).unwrap();
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
}

#[test]
fn plain_native_profile_leaves_opaque_native_files_alone() {
    let f = fixture();
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    write(
        &root.join("models.json"),
        "intentionally malformed fixture models\n",
    );
    write(
        &root.join("auth.json"),
        "intentionally malformed fixture auth\n",
    );
    let before = snapshot(&root);
    success(&f.manage(&["show", PROFILE]));
    success(&f.manage(&["apply", PROFILE]));
    let output = run(&mut launch(&f, PROFILE, &f.sandbox.0));
    assert_eq!(fields(&output).last(), Some(&"argv"));
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), before);
}

fn provision_project(f: &Fixture, cwd: &Path) {
    let catalog = model_catalog(&["work", "fast"]);
    write(
        &f.config.join("config.toml"),
        format!("{catalog}[common]\nmodel = 'work'\nmodels = ['work', 'fast']\n"),
    );
    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fast'\n",
    );
}

#[test]
fn profile_clean_preview_lists_registered_overlays_in_id_order() {
    let f = fixture();
    let mut roots = [f.sandbox.join("project one"), f.sandbox.join("project two")];
    roots.sort_by_key(|root| project_id(root));
    for root in roots.iter().rev() {
        provision_project(&f, root);
        success(&project(&f, &["apply", PROFILE], root));
    }
    let [first, second] = roots;
    let first_overlay = overlay(&f, PROFILE, &first);
    let second_overlay = overlay(&f, PROFILE, &second);
    fs::remove_file(&first_overlay).unwrap();

    let before = snapshot(&f.sandbox.0);
    let preview = f.manage(&["clean", PROFILE, "--dry-run"]);
    success(&preview);
    assert!(preview.stderr.is_empty(), "{preview:?}");
    assert_eq!(snapshot(&f.sandbox.0), before);
    let report = String::from_utf8(preview.stdout).unwrap();
    assert_eq!(
        report,
        format!(
            "Would clean matching registered outputs.\n\
             Launcher: {:?}\nLocator: {:?}\nLaunch spec: {:?}\n\
             Project root: {first:?}\nManaged overlay path: {first_overlay:?}\n\
             Project root: {second:?}\nManaged overlay path: {second_overlay:?}\n",
            f.entry(),
            f.bin.join(LOCATOR),
            f.data.join(SPEC),
        )
    );
}

#[test]
fn replaced_overlay_diagnostics_keep_registration_and_replacement() {
    let f = fixture();
    let cwd = f.sandbox.join("project with spaces");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    let saved = f.sandbox.join("saved overlay");
    fs::rename(&compiled, &saved).unwrap();
    write(&compiled, "user replacement\n");

    let before = snapshot(&f.sandbox.0);
    let mut outputs = vec![run(&mut launch(&f, PROFILE, &cwd))];
    for args in [
        &["show", PROFILE][..],
        &["apply", PROFILE],
        &["apply", PROFILE, "--dry-run"],
        &["clean", PROFILE, "--dry-run"],
        &["clean", PROFILE],
    ] {
        let output = project(&f, args, &cwd);
        assert!(
            snapshot(&f.sandbox.0) == before,
            "{args:?} modified the publication after detecting the replacement: {}",
            message(&output)
        );
        outputs.push(output);
    }
    for output in outputs {
        assert!(!output.status.success(), "{output:?}");
        let diagnostic = message(&output);
        assert!(
            diagnostic.contains(compiled.to_str().unwrap()),
            "{diagnostic}"
        );
        let lower = diagnostic.to_ascii_lowercase();
        assert!(!lower.contains("would unregister"), "{diagnostic}");
        assert!(
            ["move", "restore", "rename", "back up", "preserve"]
                .iter()
                .any(|hint| lower.contains(hint)),
            "{diagnostic}"
        );
    }

    fs::rename(saved, &compiled).unwrap();
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    success(&project(&f, &["clean", PROFILE], &cwd));
    assert_model(&f, PROFILE, &cwd, "pi-work");
}

// Decode literal shell words as data. Refuse substitutions, expansion and
// operators instead of evaluating the printed command in a shell.
pub(super) fn literal_shell_words(command: &str) -> Vec<String> {
    let mut input = command.chars().peekable();
    let mut words = Vec::new();
    while input.peek().is_some() {
        if input.next_if(|ch| ch.is_whitespace()).is_some() {
            continue;
        }
        let mut word = String::new();
        while let Some(ch) = input.next_if(|ch| !ch.is_whitespace()) {
            match ch {
                '\'' => loop {
                    let quoted = input.next().expect("unterminated single quote");
                    if quoted == '\'' {
                        break;
                    }
                    word.push(quoted);
                },
                '"' => loop {
                    let quoted = input.next().expect("unterminated double quote");
                    match quoted {
                        '"' => break,
                        '$' | '`' => panic!("unescaped shell expansion in {command}"),
                        '\\' => {
                            let escaped = input.next().expect("truncated escape");
                            if !matches!(escaped, '$' | '`' | '"' | '\\') {
                                word.push('\\');
                            }
                            word.push(escaped);
                        }
                        _ => word.push(quoted),
                    }
                },
                '\\' => word.push(input.next().expect("truncated escape")),
                plain if plain.is_ascii_alphanumeric() || "_./=-:".contains(plain) => {
                    word.push(plain)
                }
                _ => panic!("unexpected shell syntax in {command}"),
            }
        }
        words.push(word);
    }
    words
}

#[test]
fn missing_and_stale_overlay_recovery_identifies_actual_paths() {
    let mut f = fixture();
    let config = f.sandbox.join("config with ' and \" quotes");
    fs::rename(&f.config, &config).unwrap();
    f.config = config;
    f.data = f.sandbox.join("override with ' and \" quotes");
    let cwd = f.sandbox.join("project with ' and \" quotes");
    let pryce = f.sandbox.join("custom ' and \" bin/pryce");
    fs::create_dir(pryce.parent().unwrap()).unwrap();
    success(&run(f.sandbox.command("/bin/cp").arg(PRYCE).arg(&pryce)));
    provision_project(&f, &cwd);
    let manage = |project: bool| {
        let mut command = f.sandbox.command(&pryce);
        command
            .env("PRYCE_DATA_DIR", &f.data)
            .args(["apply", PROFILE, "--config-dir"])
            .arg(&f.config);
        if project {
            command.arg("--project").arg(&cwd);
        }
        run(&mut command)
    };

    success(&manage(true));
    let compiled = overlay(&f, PROFILE, &cwd);
    for stale in [false, true] {
        if stale {
            write(
                &f.config.join(PROFILE_LOCAL),
                "[settings]\nmodel = 'fast'\n",
            );
            success(&manage(false));
        } else {
            fs::remove_file(&compiled).unwrap();
        }
        let error = assert_rejected(&f, launch(&f, PROFILE, &cwd));
        let assignment = "PRYCE_DATA_DIR=";
        let command = error
            .lines()
            .find_map(|line| line.find(assignment).map(|start| &line[start..]))
            .unwrap_or_else(|| panic!("no recovery command with the data directory: {error}"));
        let words = literal_shell_words(command);
        assert_eq!(words.len(), 8, "{error}");
        assert_eq!(words[0], format!("{assignment}{}", f.data.display()));
        assert_eq!(Path::new(&words[1]), pryce);
        for (option, expected) in [
            ("--config-dir", f.config.to_str().unwrap()),
            ("apply", PROFILE),
            ("--project", cwd.to_str().unwrap()),
        ] {
            assert!(
                words[2..].windows(2).any(|pair| pair == [option, expected]),
                "{error}"
            );
        }
        // Invoke the trusted fixture paths directly with a fresh environment.
        success(&manage(true));
        assert_model(&f, PROFILE, &cwd, "pi-fast");
    }
    absent(&f.sandbox.join("state files"));
}

#[test]
fn specific_selectors_cannot_hide_illegal_project_selections() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\nmodels = ['work', 'review']\n",
    );
    let cwd = f.sandbox.join("shared project");
    fs::create_dir(&cwd).unwrap();
    for (layer, path) in [
        ("L5", cwd.join(".pryce.toml")),
        (
            "L6",
            f.config.join(format!("projects/{}.toml", project_id(&cwd))),
        ),
    ] {
        for (selector, invalid) in [("common", "review"), ("hosts.pi", "fast")] {
            write(
                &path,
                format!("[{selector}]\nmodel = '{invalid}'\n[profiles.pi-work]\nmodel = 'work'\n"),
            );
            for args in [
                &["show", PROFILE][..],
                &["apply", PROFILE, "--dry-run"],
                &["apply", PROFILE],
            ] {
                let mut command = management(&f, args);
                command
                    .env("LAB_API_KEY", LAB_KEY)
                    .arg("--project")
                    .arg(&cwd);
                let error = assert_rejected(&f, command);
                let source = path.file_name().unwrap().to_str().unwrap();
                assert!(
                    (error.contains(layer) || error.contains(source)) && error.contains(selector),
                    "{error}"
                );
            }
        }
        fs::remove_file(path).unwrap();
    }

    write(
        &f.config.join("profiles/pi-other.toml"),
        "host = 'pi'\n[settings]\nmodel = 'review'\n",
    );
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n[profiles.pi-other]\nmodel = 'review'\n",
    );
    for (profile, provider, model) in [
        (PROFILE, "office-gateway", "pi-work"),
        (OTHER, "lab-gateway", "pi-review"),
    ] {
        success(&run(management(&f, &["apply", profile])
            .env("LAB_API_KEY", LAB_KEY)
            .arg("--project")
            .arg(&cwd)));
        let launched = run(launch(&f, profile, &cwd).env("LAB_API_KEY", LAB_KEY));
        assert_selection(&launched, &f, profile, &cwd, provider, model, &[]);
    }
}

#[test]
fn native_account_rejects_each_explicit_field_in_both_local_layers() {
    let f = fixture();
    write(&f.config.join("config.toml"), model_catalog(&["work"]));
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    for (source, prefix) in [("config.local.toml", LOCAL_TOML), (PROFILE_LOCAL, "")] {
        f.configured(LOCAL_TOML);
        let path = f.config.join(source);
        write(&path, format!("{prefix}{NATIVE_ACCOUNT}"));
        success(&f.manage(&["show", PROFILE]));
        for (field, value) in [
            ("protocol", "openai-completions"),
            ("base_url", "https://fixture-private.example.invalid/v1"),
            ("key_env", "FIXTURE_PRIVATE_API_KEY"),
            ("secret", PRIVATE_FIXTURE_VALUE),
        ] {
            write(
                &path,
                format!("{prefix}{NATIVE_ACCOUNT}{field} = '{value}'\n"),
            );
            let error = assert_rejected(&f, management(&f, &["apply", PROFILE]));
            let lower = error.to_ascii_lowercase();
            assert!(lower.contains(field) && lower.contains("native"), "{error}");
            assert!(
                ["remove", "omit", "only"]
                    .iter()
                    .any(|word| lower.contains(word)),
                "{error}"
            );
            if field != "protocol" {
                assert!(!error.contains(value), "{error}");
            }
        }
    }
}

#[test]
fn explicit_routes_reject_invalid_accounts_with_credentials_available() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    let management_with_key = |action| {
        let mut command = management(&f, &[action, PROFILE]);
        command.env("LAB_API_KEY", LAB_KEY);
        command
    };
    success(&run(&mut management_with_key("show")));

    let source = format!("{LOCAL_TOML}{EXPLICIT_ACCOUNTS}");
    let protocol = "protocol = \"openai-completions\"\n";
    for (from, to, reasons) in [
        (
            "office-gateway",
            "openai",
            &["custom provider", "built-in", "builtin"][..],
        ),
        (
            protocol,
            "protocol = 'invalid-protocol'\n",
            &["protocol", "configuration"],
        ),
        (protocol, "", &["protocol", "openai-completions"]),
        (
            "lab-gateway",
            "OFFICE-Gateway",
            &["distinct", "duplicate", "case"],
        ),
    ] {
        f.configured(&source.replacen(from, to, 1));
        let error = assert_rejected(&f, management_with_key("apply"));
        let lower = error.to_ascii_lowercase();
        assert!(
            reasons.iter().any(|reason| lower.contains(reason)),
            "{error}"
        );
    }
    for endpoint in [
        "https://user:fixture-private@example.invalid/v1",
        "https://example.invalid/v1?credential=fixture-private",
        "https://example.invalid/v1#fixture-private",
        "ftp://example.invalid/v1",
    ] {
        f.configured(&source.replacen("https://office.example.invalid/v1", endpoint, 1));
        let error = assert_rejected(&f, management_with_key("apply"));
        assert!(
            error.contains("endpoint") || error.contains("HTTP"),
            "{error}"
        );
        assert!(
            !error.contains(endpoint) && !error.contains("fixture-private"),
            "{error}"
        );
    }
}

#[test]
fn a_delivered_explicit_provider_id_cannot_become_a_native_binding() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let root = f.data.join(ROOT);
    let before = snapshot(&root);
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), before);
    let native = NATIVE_ACCOUNT.replace("native-office", "office-gateway");
    f.configured(&format!("{LOCAL_TOML}{native}"));
    let error = assert_rejected(&f, management(&f, &["apply", PROFILE]));
    assert!(
        error.contains("explicit binding") && error.contains("native provider"),
        "{error}"
    );

    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    success(&f.manage(&["apply", PROFILE]));
    assert_model(&f, PROFILE, &f.sandbox.0, "pi-work");
}

#[test]
fn enabled_lists_are_validated_and_an_unset_default_leaves_pi_in_charge() {
    let f = fixture();
    configure_explicit(&f);
    let store = private_store(&f, OFFICE_KEY);
    let local = f.config.join(PROFILE_LOCAL);
    let apply = || {
        let mut command = management(&f, &["apply", PROFILE]);
        command.env("LAB_API_KEY", LAB_KEY);
        command
    };
    success(&run(&mut apply()));
    for (list, reason) in [
        ("[]", "default"),
        ("{ add = ['fast'], remove = ['fast'] }", "overlap"),
        ("['work', 'work']", "duplicate"),
        ("['fast']", "default"),
    ] {
        write(&local, format!("[settings]\nmodels = {list}\n"));
        let error = assert_rejected(&f, apply());
        assert!(error.to_ascii_lowercase().contains(reason), "{error}");
    }

    // A valid list alone does not select a model or require credentials.
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodels = ['review', 'work']\n",
    );
    fs::remove_file(&local).unwrap();
    fs::remove_file(store).unwrap();
    success(&f.manage(&["apply", PROFILE]));
    let models = f.data.join(ROOT).join("models.json");
    let native_before = snapshot(&f.data.join(ROOT));
    for list in [None, Some("[]")] {
        if let Some(list) = list {
            write(&local, format!("[settings]\nmodels = {list}\n"));
        }
        success(&f.manage(&["apply", PROFILE]));
        let args = ["--provider", "native-choice", "--model", "chosen-in-pi"];
        let output = run(launch(&f, PROFILE, &f.sandbox.0).args(args));
        assert!(fields(&output).ends_with(&["argv", args[0], args[1], args[2], args[3]]));
        assert_eq!(snapshot(&f.data.join(ROOT)), native_before);
        if models.exists() {
            let providers = &read_json(&models)["providers"];
            assert!(
                providers.get("office-gateway").is_none() && providers.get("lab-gateway").is_none()
            );
        }
    }
}

#[test]
fn profile_clean_keeps_conflicting_overlay_evidence_until_the_next_clean() {
    for obstruct_directory in [false, true] {
        let f = fixture();
        let cwd = f.sandbox.join("conflicting project");
        let other = f.sandbox.join("ordinary project");
        for path in [&cwd, &other] {
            provision_project(&f, path);
            success(&project(&f, &["apply", PROFILE], path));
        }
        let root = native_state(&f.data);
        let native_before = snapshot(&root);
        let compiled = overlay(&f, PROFILE, &cwd);
        let ordinary = overlay(&f, PROFILE, &other);
        let blocked = if obstruct_directory {
            compiled.parent().unwrap()
        } else {
            compiled.as_path()
        };
        let saved = f.sandbox.join("saved registration artifact");
        fs::rename(blocked, &saved).unwrap();
        if obstruct_directory {
            let user_dir = f.sandbox.join("user project output");
            write(&user_dir.join("overlay.json"), "user replacement\n");
            symlink(user_dir, blocked).unwrap();
        } else {
            write(blocked, "user replacement\n");
        }
        let check_conflict = |output: Output| {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            let report = message(&output);
            assert!(report.contains(compiled.to_str().unwrap()), "{report}");
            assert!(has_named_command(&report, "clean"), "{report}");
            let lower = report.to_ascii_lowercase();
            assert!(
                ["move", "rename", "relocate"]
                    .iter()
                    .any(|word| lower.contains(word)),
                "{report}"
            );
            assert!(!report.contains("--project"), "{report}");
        };

        let before_preview = snapshot(&f.sandbox.0);
        let preview = f.manage(&["clean", PROFILE, "--dry-run"]);
        assert!(preview.stdout.is_empty(), "{preview:?}");
        assert!(
            snapshot(&f.sandbox.0) == before_preview,
            "preview wrote files"
        );
        let actual = f.manage(&["clean", PROFILE]);
        for path in [ordinary, f.entry(), f.bin.join(LOCATOR), f.data.join(SPEC)] {
            absent(&path);
        }
        assert_eq!(fs::read_to_string(&compiled).unwrap(), "user replacement\n");
        let retry = f.manage(&["clean", PROFILE]);
        assert_eq!(fs::read_to_string(&compiled).unwrap(), "user replacement\n");
        for output in [preview, actual, retry] {
            check_conflict(output);
        }

        let moved = f.sandbox.join("moved replacement");
        fs::rename(blocked, &moved).unwrap();
        fs::rename(saved, blocked).unwrap();
        success(&f.manage(&["clean", PROFILE]));
        absent(&compiled);
        let moved_file = if obstruct_directory {
            moved.join("overlay.json")
        } else {
            moved
        };
        assert_eq!(
            fs::read_to_string(moved_file).unwrap(),
            "user replacement\n"
        );
        assert_eq!(snapshot(&root), native_before);
        success(&f.manage(&["clean", PROFILE]));
    }
}
