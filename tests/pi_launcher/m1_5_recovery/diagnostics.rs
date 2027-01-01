use super::*;
use std::net::TcpListener;

const APPLY: &[&str] = &["apply", PROFILE];
const SHOW: &[&str] = &["show", PROFILE];
const UNREGISTER_PREVIEW: &[&str] = &["clean", PROFILE, "--dry-run"];
const OFFICE: &str = "office-gateway";
const LAB: &str = "lab-gateway";

struct ReadOnly {
    listener: TcpListener,
    proxy_url: String,
    private_files: [PathBuf; 2],
}

impl ReadOnly {
    fn new(f: &Fixture) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy_url = format!("http://{}", listener.local_addr().unwrap());
        append(
            &f.config.join("config.local.toml"),
            &format!(
                "[common]\nproxy = 'observe'\n[proxies.observe]\ncandidates = [{proxy_url:?}]\n"
            ),
        );
        let secret = private_store(f, OFFICE_KEY);
        let auth = f.data.join(ROOT).join("auth.json");
        Self {
            listener,
            proxy_url,
            private_files: [secret, auth],
        }
    }

    fn run_watching(
        &self,
        f: &Fixture,
        args: &[&str],
        cwd: Option<&Path>,
        json: bool,
        extra_watch: &[PathBuf],
    ) -> Output {
        let before = snapshot(&f.sandbox.0);
        let mut watched = self.private_files.to_vec();
        watched.extend(extra_watch.iter().cloned());
        let watch = watch_reads(&watched);
        let mut command = management(f, args);
        if let Some(cwd) = cwd {
            command.arg("--project").arg(cwd);
        }
        if json {
            command.arg("--json");
        }
        let output = run(&mut command);
        assert_unread(&watch);
        assert_eq!(
            self.listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock,
            "{args:?}"
        );
        no_credentials(&output.stdout);
        no_credentials(&output.stderr);
        if json {
            assert!(!message(&output).contains(&self.proxy_url), "{output:?}");
        }
        assert_eq!(snapshot(&f.sandbox.0), before, "{args:?}");
        output
    }

    fn run(&self, f: &Fixture, args: &[&str], cwd: Option<&Path>, json: bool) -> Output {
        self.run_watching(f, args, cwd, json, &[])
    }
}

fn profile(report: &Value) -> &Value {
    let profiles = report["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 1, "{report}");
    assert_eq!(profiles[0]["name"], PROFILE, "{report}");
    &profiles[0]
}

fn remedy(report: &Value, code: &str) -> String {
    let issue = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == code && issue["severity"] == "error")
        .unwrap_or_else(|| panic!("missing {code}: {report}"));
    assert_eq!(issue["profile"], PROFILE, "{report}");
    issue["remedy"].as_str().unwrap().to_ascii_lowercase()
}

fn text_error(output: &Output) -> String {
    failure(output);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn assert_native_show(report: &Value, recovery: &str) {
    let row = profile(report);
    assert_eq!(row["config"], "valid", "{report}");
    assert_eq!(row["applied"], "unknown", "{report}");
    assert_eq!(row["credentials"], "not_checked", "{report}");
    assert_eq!(row["proxy"], "not_checked", "{report}");
    assert_eq!(row["recovery"], recovery, "{report}");
}

fn native_publications(previous_explicit: bool) -> (Fixture, ReadOnly, PathBuf) {
    let f = fixture();
    if !previous_explicit {
        success(&f.manage(APPLY));
        absent(&f.data.join(ROOT).join("models.json"));
    }
    configure_explicit(&f);
    let read_only = ReadOnly::new(&f);
    let publish = || success(&run(management(&f, APPLY).env("LAB_API_KEY", LAB_KEY)));
    publish();
    if previous_explicit {
        append(
            &f.config.join("config.local.toml"),
            "[env]\nEDITOR = 'fixture-editor'\n",
        );
        publish();
    }
    let root = native_state(&f.data);
    write(
        &root.join("auth.json"),
        format!(r#"{{"user":"{AUTH_KEY}"}}"#),
    );
    let models = root.join("models.json");
    let current = read_json(&models);
    assert!(current["providers"][LAB].is_object(), "{current}");
    assert!(current["providers"][OFFICE].is_object(), "{current}");
    let output = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let report = json_report(&output, "apply", 0, true);
    assert_eq!(profile(&report)["recovery"], "available", "{report}");
    assert_eq!(profile(&report)["publication"], "would_publish", "{report}");
    (f, read_only, models)
}

fn assert_clean_then_apply(text: &str) {
    assert!(
        text.split_once("clean")
            .is_some_and(|(_, next)| next.contains("apply")),
        "{text}"
    );
}

fn assert_preserve_edited_row(text: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("row")
            && ["back up", "backup", "copy", "save"]
                .iter()
                .any(|word| lower.contains(word))
            && ["move", "aside", "out of"]
                .iter()
                .any(|word| lower.contains(word)),
        "{text}"
    );
}

fn assert_repair_models(text: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("models.json")
            && ["repair", "fix", "correct"]
                .iter()
                .any(|word| lower.contains(word)),
        "{text}"
    );
}

#[test]
fn a_missing_managed_row_can_still_be_restored() {
    let (f, read_only, models) = native_publications(true);
    let mut current = read_json(&models);
    current["providers"]
        .as_object_mut()
        .unwrap()
        .remove(OFFICE)
        .unwrap();
    write_json(&models, &current);

    let show = read_only.run(&f, SHOW, None, false);
    let diagnostic = text_error(&show);
    assert!(
        diagnostic.contains(models.to_str().unwrap()) && diagnostic.contains(OFFICE),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("Recovery: available"), "{diagnostic}");
    assert!(
        has_named_command(&diagnostic, "clean") && has_named_command(&diagnostic, "apply"),
        "{diagnostic}"
    );
    let show = read_only.run(&f, SHOW, None, true);
    let show = json_report(&show, "show", 1, false);
    assert_native_show(&show, "available");

    let preview = read_only.run(&f, RESTORE_PREVIEW, None, false);
    success(&preview);
    let text = message(&preview);
    assert!(
        text.contains("Would restore") && text.contains(models.to_str().unwrap()),
        "{text}"
    );
    let preview = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let preview = json_report(&preview, "apply", 0, true);
    assert_eq!(profile(&preview)["recovery"], "available", "{preview}");
    assert_eq!(
        profile(&preview)["publication"],
        "would_publish",
        "{preview}"
    );
    assert_eq!(profile(&preview)["models_path"], json!(models), "{preview}");
    assert_clean_then_apply(&remedy(&show, "native_conflict"));
}

enum NativeFault {
    Edited,
    Malformed,
    MissingAndEdited,
    NonObjectProviders,
}

fn check_blocked_native_restore(fault: NativeFault) {
    use NativeFault::*;

    let (f, read_only, models) = native_publications(!matches!(fault, NonObjectProviders));
    let mut current = read_json(&models);
    match fault {
        Edited | MissingAndEdited => {
            current["providers"][OFFICE]["baseUrl"] = json!(PRIVATE_FIXTURE_VALUE);
            if matches!(fault, MissingAndEdited) {
                // The missing ID sorts before the edited one.
                current["providers"]
                    .as_object_mut()
                    .unwrap()
                    .remove(LAB)
                    .unwrap();
            }
            write_json(&models, &current);
        }
        Malformed => write(&models, format!(r#"{{"{PRIVATE_FIXTURE_VALUE}":"#)),
        NonObjectProviders => {
            current["providers"] = json!([PRIVATE_FIXTURE_VALUE]);
            write_json(&models, &current);
        }
    }

    let show_text = read_only.run(&f, SHOW, None, false);
    let restore_text = read_only.run(&f, RESTORE_PREVIEW, None, false);
    let show = read_only.run(&f, SHOW, None, true);
    let restore = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let show = json_report(&show, "show", 1, false);
    let restore = json_report(&restore, "apply", 1, true);
    let show_text = text_error(&show_text);
    let restore_text = text_error(&restore_text);
    assert!(
        show_text.contains("Recovery: unknown") && profile(&restore)["recovery"] != "available",
        "{show_text}\nshow: {show}\nrestore: {restore}"
    );
    assert_native_show(&show, "unknown");
    assert_ne!(
        profile(&restore)["publication"],
        "would_publish",
        "{restore}"
    );
    assert!(!restore_text.contains("Would restore"), "{restore_text}");
    let show_remedy = remedy(&show, "native_conflict");
    let restore_remedy = remedy(&restore, "native_conflict");
    match fault {
        Edited => {
            for text in [&show_text, &restore_text] {
                assert!(
                    text.contains(OFFICE) && text.contains(models.to_str().unwrap()),
                    "{text}"
                );
                assert_preserve_edited_row(text);
            }
            assert_preserve_edited_row(&show_remedy);
            assert_preserve_edited_row(&restore_remedy);
        }
        MissingAndEdited => {
            assert!(restore_text.contains(OFFICE), "{restore_text}");
            assert_preserve_edited_row(&restore_text);
            assert_preserve_edited_row(&restore_remedy);
        }
        Malformed | NonObjectProviders => {
            for text in [&show_text, &restore_text, &show_remedy, &restore_remedy] {
                assert_repair_models(text);
            }
        }
    }
}

#[test]
fn an_edited_managed_row_blocks_restore() {
    check_blocked_native_restore(NativeFault::Edited);
}

#[test]
fn malformed_models_json_blocks_restore() {
    check_blocked_native_restore(NativeFault::Malformed);
}

#[test]
fn a_first_missing_row_does_not_mask_a_later_edited_row() {
    check_blocked_native_restore(NativeFault::MissingAndEdited);
}

#[test]
fn non_object_providers_block_restore_to_an_implicit_native_plan() {
    check_blocked_native_restore(NativeFault::NonObjectProviders);
}

fn project_publications() -> (Fixture, ReadOnly, PathBuf, PathBuf) {
    let f = fixture();
    configure_explicit(&f);
    let read_only = ReadOnly::new(&f);
    let cwd = f.sandbox.join("registered checkout");
    let selectors = cwd.join(".pryce.toml");
    for model in ["fast", "work"] {
        write(
            &selectors,
            format!("[profiles.pi-work]\nmodel = '{model}'\n"),
        );
        success(&project(&f, APPLY, &cwd));
    }
    native_state(&f.data);
    let compiled = overlay(&f, PROFILE, &cwd);
    let output = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let report = json_report(&output, "apply", 0, true);
    assert_eq!(profile(&report)["recovery"], "available", "{report}");
    assert_eq!(
        profile(&report)["project_paths"],
        json!([compiled]),
        "{report}"
    );
    (f, read_only, cwd, compiled)
}

fn replace_overlay(f: &Fixture, compiled: &Path) -> PathBuf {
    let original = f.sandbox.join("original overlay");
    fs::rename(compiled, &original).unwrap();
    fs::copy(&original, compiled).unwrap();
    assert_eq!(fs::read(compiled).unwrap(), fs::read(&original).unwrap());
    assert_ne!(file_receipt(compiled), file_receipt(&original));
    original
}

fn assert_overlay_action(text: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("overlay")
            && ["move", "preserve", "back up", "restore"]
                .iter()
                .any(|word| lower.contains(word)),
        "{text}"
    );
}

#[test]
fn replacing_an_overlay_blocks_project_show_recovery_and_restore_preview() {
    let (f, read_only, cwd, compiled) = project_publications();
    replace_overlay(&f, &compiled);
    let show_text = read_only.run(&f, SHOW, Some(&cwd), false);
    let restore_text = read_only.run(&f, RESTORE_PREVIEW, None, false);
    let show = read_only.run(&f, SHOW, Some(&cwd), true);
    let restore = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let show = json_report(&show, "show", 1, false);
    let restore = json_report(&restore, "apply", 1, true);
    for text in [text_error(&show_text), text_error(&restore_text)] {
        assert!(text.contains(compiled.to_str().unwrap()), "{text}");
        assert_overlay_action(&text);
    }
    assert!(
        text_error(&show_text).contains("Recovery: unknown")
            && profile(&restore)["recovery"] != "available",
        "{}\nshow: {show}\nrestore: {restore}",
        message(&show_text)
    );
    assert_native_show(&show, "unknown");
    assert_eq!(profile(&show)["project"], "unknown", "{show}");
    assert_eq!(profile(&show)["matched_project_root"], json!(cwd), "{show}");
    assert_ne!(
        profile(&restore)["publication"],
        "would_publish",
        "{restore}"
    );
    assert_overlay_action(&remedy(&show, "project_conflict"));
    assert_overlay_action(&remedy(&restore, "project_conflict"));
}

fn announces_revocation(text: &str) -> bool {
    text.to_ascii_lowercase()
        .lines()
        .any(|line| line.contains("would") && line.contains("revok") && line.contains("recover"))
}

#[test]
fn unregistration_preview_only_announces_revocation_after_preflight() {
    let (f, read_only, cwd, compiled) = project_publications();
    let output = read_only.run(&f, UNREGISTER_PREVIEW, Some(&cwd), true);
    let report = json_report(&output, "clean", 0, true);
    assert_eq!(profile(&report)["recovery"], "would_revoke", "{report}");
    assert_eq!(profile(&report)["publication"], "would_publish", "{report}");
    let output = read_only.run(&f, UNREGISTER_PREVIEW, Some(&cwd), false);
    success(&output);
    let text = message(&output);
    assert!(announces_revocation(&text), "{text}");
    assert!(
        text.contains("Would unregister") && text.contains(cwd.to_str().unwrap()),
        "{text}"
    );

    let original = replace_overlay(&f, &compiled);
    let output = read_only.run(&f, UNREGISTER_PREVIEW, Some(&cwd), true);
    let report = json_report(&output, "clean", 1, true);
    let output = read_only.run(&f, UNREGISTER_PREVIEW, Some(&cwd), false);
    let diagnostic = text_error(&output);
    assert!(
        diagnostic.contains(compiled.to_str().unwrap()),
        "{diagnostic}"
    );
    assert_overlay_action(&diagnostic);
    assert_overlay_action(&remedy(&report, "project_conflict"));
    assert!(
        profile(&report)["recovery"] != "would_revoke" && !announces_revocation(&diagnostic),
        "{report}\n{diagnostic}"
    );
    assert_ne!(profile(&report)["publication"], "would_publish", "{report}");
    assert!(!diagnostic.contains("Would unregister"), "{diagnostic}");

    fs::rename(original, compiled).unwrap();
    let output = read_only.run(&f, RESTORE_PREVIEW, None, true);
    let report = json_report(&output, "apply", 0, true);
    assert_eq!(profile(&report)["recovery"], "available", "{report}");
}

#[test]
fn replacing_an_overlay_blocks_plain_show_without_project_flag_or_native_reads() {
    let f = fixture();
    configure_explicit(&f);
    let read_only = ReadOnly::new(&f);
    success(&f.manage(APPLY));
    let cwd = f.sandbox.join("registered checkout");
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fast'\n",
    );
    success(&project(&f, APPLY, &cwd));
    let other = f.sandbox.join("other checkout");
    fs::create_dir(&other).unwrap();
    let root = native_state(&f.data);
    write(
        &root.join("auth.json"),
        format!(r#"{{"user":"{AUTH_KEY}"}}"#),
    );
    let compiled = overlay(&f, PROFILE, &cwd);
    replace_overlay(&f, &compiled);

    let models_watch = [root.join("models.json")];
    for selected in [None, Some(other.as_path())] {
        let show = read_only.run_watching(&f, SHOW, selected, true, &models_watch);
        let show = json_report(&show, "show", 1, false);
        assert_native_show(&show, "unknown");
        if selected.is_none() {
            assert_eq!(profile(&show)["project"], "not_checked", "{show}");
        }
        assert_overlay_action(&remedy(&show, "project_conflict"));
    }
    let restore = read_only.run_watching(&f, RESTORE_PREVIEW, None, true, &models_watch);
    let restore = json_report(&restore, "apply", 1, true);
    assert_overlay_action(&remedy(&restore, "project_conflict"));
}

#[test]
fn explicit_to_native_models_faults_block_show_recovery_and_proxy_probe() {
    enum ReverseFault {
        Malformed,
        NonObjectProviders,
        ConflictingRow,
        Oversize,
    }
    use ReverseFault::*;

    let pure_native = fixture();
    success(&pure_native.manage(APPLY));
    let models = native_state(&pure_native.data).join("models.json");
    write(&models, r#"{"providers":{}}"#);
    write(
        &pure_native.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nproxy = 'off'\n",
    );
    success(&pure_native.manage(APPLY));
    let watch = watch_reads(&[models]);
    let show = json_report(
        &pure_native.manage(&["show", PROFILE, "--json"]),
        "show",
        0,
        false,
    );
    assert_unread(&watch);
    assert_eq!(profile(&show)["recovery"], "available", "{show}");

    for fault in [Malformed, NonObjectProviders, ConflictingRow, Oversize] {
        for switch_back_explicit in [false, true] {
            let f = fixture();
            configure_explicit(&f);
            let read_only = ReadOnly::new(&f);
            success(&f.manage(APPLY));
            let explicit_profile = fs::read_to_string(f.config.join(PROFILE_TOML)).unwrap();
            write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
            success(&f.manage(APPLY));
            let root = native_state(&f.data);
            let models = root.join("models.json");
            match fault {
                Malformed => write(&models, format!(r#"{{"{PRIVATE_FIXTURE_VALUE}":"#)),
                NonObjectProviders => write(
                    &models,
                    format!(r#"{{"providers":["{PRIVATE_FIXTURE_VALUE}"]}}"#),
                ),
                ConflictingRow => write(
                    &models,
                    format!(
                        r#"{{"providers":{{"{OFFICE}":{{"models":[{{"id":"{PRIVATE_FIXTURE_VALUE}"}}]}}}}}}"#
                    ),
                ),
                Oversize => {
                    let payload = "x".repeat(256 * 1024 - 160);
                    write(
                        &models,
                        format!(r#"{{"providers":{{}},"pad":"{payload}"}}"#),
                    );
                }
            }
            if switch_back_explicit {
                write(&f.config.join(PROFILE_TOML), &explicit_profile);
            }

            let show = read_only.run(&f, SHOW, None, true);
            let restore = read_only.run(&f, RESTORE_PREVIEW, None, true);
            let show = json_report(&show, "show", 1, false);
            let restore = json_report(&restore, "apply", 1, true);
            assert_native_show(&show, "unknown");
            assert_ne!(
                profile(&restore)["publication"],
                "would_publish",
                "{restore}"
            );
            let expected_code = if matches!(fault, Oversize) {
                "capacity_exceeded"
            } else {
                "native_conflict"
            };
            remedy(&show, expected_code);
            remedy(&restore, expected_code);
        }
    }
}

#[test]
fn invalid_config_still_checks_live_managed_rows_for_recovery() {
    let (f, read_only, models) = native_publications(true);
    write(&f.config.join(PROFILE_TOML), "host = [invalid\n");

    let healthy = read_only.run(&f, SHOW, None, true);
    let healthy = json_report(&healthy, "show", 1, false);
    assert_eq!(profile(&healthy)["config"], "invalid", "{healthy}");
    assert_eq!(profile(&healthy)["recovery"], "available", "{healthy}");
    assert_eq!(profile(&healthy)["proxy"], "not_checked", "{healthy}");
    remedy(&healthy, "config_invalid");
    let preview = read_only.run(&f, RESTORE_PREVIEW, None, true);
    json_report(&preview, "apply", 0, true);

    let mut current = read_json(&models);
    current["providers"][OFFICE]["baseUrl"] = json!(PRIVATE_FIXTURE_VALUE);
    write_json(&models, &current);
    let broken = read_only.run(&f, SHOW, None, true);
    let broken = json_report(&broken, "show", 1, false);
    assert_eq!(profile(&broken)["config"], "invalid", "{broken}");
    assert_eq!(profile(&broken)["recovery"], "unknown", "{broken}");
    assert_eq!(profile(&broken)["proxy"], "not_checked", "{broken}");
    remedy(&broken, "config_invalid");
    assert_preserve_edited_row(&remedy(&broken, "native_conflict"));
    let preview = read_only.run(&f, RESTORE_PREVIEW, None, true);
    json_report(&preview, "apply", 1, true);
}

#[test]
fn replacing_unrelated_registered_overlay_blocks_show_and_restore_preflight() {
    let (f, read_only, models) = native_publications(false);
    let cwd_a = f.sandbox.join("project alpha");
    let cwd_b = f.sandbox.join("project beta");
    write(
        &cwd_a.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fast'\n",
    );
    write(
        &cwd_b.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd_a));
    success(&project(&f, &["apply", PROFILE], &cwd_b));

    let overlay_a = overlay(&f, PROFILE, &cwd_a);
    let original_a = f.sandbox.join("original alpha overlay");
    fs::rename(&overlay_a, &original_a).unwrap();
    fs::copy(&original_a, &overlay_a).unwrap();

    let extra = std::slice::from_ref(&models);
    let show_plain = read_only.run_watching(&f, SHOW, None, true, extra);
    let show_a = read_only.run_watching(&f, SHOW, Some(&cwd_a), true, extra);
    let show_b = read_only.run_watching(&f, SHOW, Some(&cwd_b), true, extra);
    let restore_preview = read_only.run_watching(&f, RESTORE_PREVIEW, None, true, extra);
    let restore_apply = read_only.run_watching(&f, RESTORE, None, true, extra);
    let show_plain = json_report(&show_plain, "show", 1, false);
    let show_a = json_report(&show_a, "show", 1, false);
    let show_b = json_report(&show_b, "show", 1, false);
    let restore_preview = json_report(&restore_preview, "apply", 1, true);
    let restore_apply = json_report(&restore_apply, "apply", 1, false);

    for show in [&show_plain, &show_a, &show_b] {
        assert_eq!(profile(show)["recovery"], "unknown", "{show}");
        assert_eq!(profile(show)["applied"], "unknown", "{show}");
        assert_eq!(profile(show)["credentials"], "not_checked", "{show}");
        assert_eq!(profile(show)["proxy"], "not_checked", "{show}");
        assert_eq!(profile(show)["project_paths"], json!([overlay_a]), "{show}");
        assert_overlay_action(&remedy(show, "project_conflict"));
    }
    for restore in [&restore_preview, &restore_apply] {
        assert_overlay_action(&remedy(restore, "project_conflict"));
    }

    // Corrupting backup while alpha's overlay is replaced still reports alpha's conflict before sensitive reads.
    let owner = read_json(&f.data.join(OWNER));
    let backup_file = backup(&f).join(format!(
        "{}.json",
        owner["backup"]["token"].as_str().unwrap()
    ));
    let saved_backup = f.sandbox.join("saved backup during overlay conflict");
    fs::rename(&backup_file, &saved_backup).unwrap();
    let show_bad_backup = read_only.run_watching(&f, SHOW, None, true, extra);
    let show_bad_backup = json_report(&show_bad_backup, "show", 1, false);
    assert_eq!(
        profile(&show_bad_backup)["project_paths"],
        json!([overlay_a]),
        "{show_bad_backup}"
    );
    assert_overlay_action(&remedy(&show_bad_backup, "project_conflict"));
    fs::rename(&saved_backup, &backup_file).unwrap();

    // Missing (not replaced) alpha overlay still allows restoring beta.
    fs::remove_file(&overlay_a).unwrap();
    let show_missing = json_report(&f.manage(&["show", PROFILE, "--json"]), "show", 0, false);
    while read_only.listener.accept().is_ok() {}
    assert_eq!(
        profile(&show_missing)["recovery"],
        "available",
        "{show_missing}"
    );
    json_report(
        &f.manage(&["apply", PROFILE, "--restore", "--dry-run", "--json"]),
        "apply",
        0,
        true,
    );
    json_report(
        &f.manage(&["apply", PROFILE, "--restore", "--json"]),
        "apply",
        0,
        false,
    );
    absent(&overlay(&f, PROFILE, &cwd_b));

    // After backup is consumed (owner.backup is null), replacing alpha's overlay STILL blocks plain show and show --project B.
    fs::rename(&original_a, &overlay_a).unwrap();
    let saved_a2 = f.sandbox.join("original alpha overlay 2");
    fs::rename(&overlay_a, &saved_a2).unwrap();
    fs::copy(&saved_a2, &overlay_a).unwrap();
    assert!(read_json(&f.data.join(OWNER))["backup"].is_null());
    for selected in [None, Some(cwd_a.as_path()), Some(cwd_b.as_path())] {
        let show = read_only.run_watching(&f, SHOW, selected, true, extra);
        let show = json_report(&show, "show", 1, false);
        assert_eq!(profile(&show)["recovery"], "none", "{show}");
        assert_eq!(profile(&show)["applied"], "unknown", "{show}");
        assert_eq!(profile(&show)["credentials"], "not_checked", "{show}");
        assert_eq!(profile(&show)["proxy"], "not_checked", "{show}");
        assert_eq!(
            profile(&show)["project_paths"],
            json!([overlay_a]),
            "{show}"
        );
        assert_overlay_action(&remedy(&show, "project_conflict"));
    }
}

#[test]
fn replaced_registered_overlay_blocks_base_apply_and_other_project_unregister_cleanly() {
    let (f, read_only, models) = native_publications(false);
    let cwd_a = f.sandbox.join("project alpha");
    let cwd_b = f.sandbox.join("project beta");
    write(
        &cwd_a.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'fast'\n",
    );
    write(
        &cwd_b.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, APPLY, &cwd_a));
    success(&project(&f, APPLY, &cwd_b));

    let overlay_a = overlay(&f, PROFILE, &cwd_a);
    let original_a = f.sandbox.join("original alpha overlay");
    fs::rename(&overlay_a, &original_a).unwrap();
    fs::copy(&original_a, &overlay_a).unwrap();

    append(
        &f.config.join("config.local.toml"),
        "[env]\nEDITOR = 'updated-editor'\n",
    );
    let owner_before = read_json(&f.data.join(OWNER));
    let extra = std::slice::from_ref(&models);

    for (dry_run, args, cwd) in [
        (true, &["apply", PROFILE, "--dry-run"][..], None),
        (false, APPLY, None),
        (true, UNREGISTER_PREVIEW, Some(cwd_b.as_path())),
        (false, &["clean", PROFILE][..], Some(cwd_b.as_path())),
    ] {
        let out = read_only.run_watching(&f, args, cwd, true, extra);
        let cmd = if args[0] == "clean" { "clean" } else { "apply" };
        let doc = json_report(&out, cmd, 1, dry_run);
        if cmd == "clean" {
            assert_eq!(profile(&doc)["project_paths"], json!([overlay_a]), "{doc}");
        }
        assert_overlay_action(&remedy(&doc, "project_conflict"));
    }

    assert_eq!(read_json(&f.data.join(OWNER)), owner_before);
    assert_eq!(owner_before["state"], "published");
    assert!(owner_before["backup"].is_object());
    // Original publication remains launchable in untouched project B.
    let output = run(launch(&f, PROFILE, &cwd_b)
        .env("PRYCE_PROXY", "off")
        .env("LAB_API_KEY", LAB_KEY));
    assert_selection(&output, &f, PROFILE, &cwd_b, OFFICE, "pi-work", &[]);
}
