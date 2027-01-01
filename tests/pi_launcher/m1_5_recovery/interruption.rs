use super::*;
use std::ffi::{c_int, c_long};
use std::os::unix::process::{CommandExt, ExitStatusExt};

unsafe extern "C" {
    fn ptrace(request: c_int, ...) -> c_long;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
}

const PTRACE_TRACEME: c_int = 0;
const PTRACE_SYSCALL: c_int = 24;
const PTRACE_SETOPTIONS: c_int = 0x4200;
const PTRACE_O_TRACESYSGOOD: usize = 1;
const PTRACE_O_EXITKILL: usize = 1 << 20;
const WNOHANG: c_int = 1;
const SIGTRAP: c_int = 5;
const SIGKILL: c_int = 9;

struct Trace {
    child: Child,
    reaped: bool,
}

impl Trace {
    fn wait(&mut self) -> c_int {
        let pid = self.child.id() as c_int;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut status = 0;
            match unsafe { waitpid(pid, &mut status, WNOHANG) } {
                0 => thread::sleep(Duration::from_micros(100)),
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {}
                -1 => panic!("waitpid: {}", io::Error::last_os_error()),
                _ => {
                    self.reaped = stop_signal(status).is_none();
                    return status;
                }
            }
            assert!(Instant::now() < deadline, "traced Pryce did not stop");
        }
    }

    fn control(&self, request: c_int, data: usize) {
        let result = unsafe { ptrace(request, self.child.id() as c_int, 0_usize, data) };
        assert_eq!(result, 0, "ptrace: {}", io::Error::last_os_error());
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn stop_signal(status: c_int) -> Option<c_int> {
    (status & 0xff == 0x7f).then_some((status >> 8) & 0xff)
}

// Observe the real owner and files while the child is stopped at kernel syscall
// boundaries. SIGKILL then leaves the transaction at a reproducible point.
fn interrupt_at(command: &mut Command, mut boundary: impl FnMut() -> bool) {
    unsafe {
        command.pre_exec(|| {
            if ptrace(PTRACE_TRACEME, 0, 0_usize, 0_usize) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let capture = Sandbox::new();
    let stderr = capture.join("stderr");
    let mut trace = Trace {
        child: command
            .stdout(Stdio::null())
            .stderr(fs::File::create(&stderr).unwrap())
            .spawn()
            .unwrap_or_else(|error| panic!("start traced Pryce: {error}")),
        reaped: false,
    };
    let status = trace.wait();
    assert_eq!(stop_signal(status), Some(SIGTRAP), "expected an exec stop");
    trace.control(PTRACE_SETOPTIONS, PTRACE_O_TRACESYSGOOD | PTRACE_O_EXITKILL);
    loop {
        trace.control(PTRACE_SYSCALL, 0);
        let status = trace.wait();
        assert_eq!(
            stop_signal(status),
            Some(SIGTRAP | 0x80),
            "Pryce exited or was signalled before the boundary ({status:#x}): {}",
            fs::read_to_string(&stderr).unwrap(),
        );
        if boundary() {
            trace.child.kill().unwrap();
            let status = trace.child.wait().unwrap();
            trace.reaped = true;
            assert_eq!(status.signal(), Some(SIGKILL));
            return;
        }
    }
}

fn pending(f: &Fixture, kind: &str) -> bool {
    owner_record(f)
        .is_some_and(|owner| owner["version"] == 2 && owner["transaction"]["kind"] == kind)
}

fn owner_record(f: &Fixture) -> Option<Value> {
    let Ok(bytes) = fs::read(f.data.join(OWNER)) else {
        return None;
    };
    Some(serde_json::from_slice(&bytes).expect("owner is replaced atomically"))
}

fn set_selection(f: &Fixture, name: &str) {
    write(
        &f.config.join(PROFILE_TOML),
        format!("host = 'pi'\n[settings]\nmodel = '{name}'\n"),
    );
}

fn rows_at(f: &Fixture, models: &Path, kind: &str, provider: &str, model: &str) -> bool {
    pending(f, kind)
        && models.is_file()
        && read_json(models)["providers"][provider]["models"][0]["id"] == model
}

#[test]
fn interrupted_first_publication_retracts_outputs_and_respects_native_delivery() {
    for delivered in [false, true] {
        let f = fixture();
        configure_explicit(&f);
        private_store(&f, OFFICE_KEY);
        set_selection(&f, "work");
        let root = f.data.join(ROOT);
        let models = root.join("models.json");
        interrupt_at(&mut management(&f, &["apply", PROFILE]), || {
            if delivered {
                rows_at(&f, &models, "apply", "office-gateway", "pi-work")
            } else {
                pending(&f, "apply") && root.is_dir() && !models.exists()
            }
        });
        let root = native_state(&f.data);
        let native = ["auth.json", "settings.json", "sessions"]
            .map(|name| (root.join(name), snapshot(&root.join(name))));
        recovery(&f, "interrupted");
        preview_restore(&f);
        success(&f.manage(RESTORE));
        for path in [f.entry(), f.bin.join(LOCATOR), f.data.join(SPEC)] {
            absent(&path);
        }
        if models.exists() {
            assert!(
                read_json(&models)["providers"]
                    .get("office-gateway")
                    .is_none()
            );
        }
        for (path, before) in native {
            assert_eq!(snapshot(&path), before, "{path:?}");
        }
        recovery(&f, "none");
        refuse_restore(&f);

        let corrected = EXPLICIT_ACCOUNTS.replace(
            "https://office.example.invalid/v1",
            "https://different.example.invalid/v1",
        );
        f.configured(&format!("{LOCAL_TOML}{corrected}"));
        let output = f.manage(&["apply", PROFILE]);
        if delivered {
            failure(&output);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(error.contains("binding"), "{error}");
            absent(&f.entry());
        } else {
            success(&output);
            assert_eq!(
                read_json(&models)["providers"]["office-gateway"]["baseUrl"],
                "https://different.example.invalid/v1"
            );
        }
    }
}

#[test]
fn recovering_an_interrupted_update_uses_its_direct_predecessor_and_leaves_the_older_file() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    for model in ["work", "fast"] {
        set_selection(&f, model);
        success(&f.manage(&["apply", PROFILE]));
    }
    let backup_root = backup(&f);
    let files: Vec<_> = fs::read_dir(&backup_root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| (path.clone(), snapshot(&path)))
        .collect();
    assert!(!files.is_empty());
    set_selection(&f, "review");
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(
        management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY),
        || rows_at(&f, &models, "apply", "lab-gateway", "pi-review"),
    );
    failure(&run(&mut launch(&f, PROFILE, &f.sandbox.0)));
    recovery(&f, "interrupted");
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_selection(
        &run(&mut launch(&f, PROFILE, &f.sandbox.0)),
        &f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-fast",
        &[],
    );
    for (path, before) in files {
        assert_eq!(snapshot(&path), before, "{path:?}");
    }
    recovery(&f, "none");
    refuse_restore(&f);
}

#[test]
fn restarting_an_interrupted_restore_finishes_the_same_target() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    for model in ["work", "fast"] {
        set_selection(&f, model);
        success(&f.manage(&["apply", PROFILE]));
    }
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(&mut management(&f, RESTORE), || {
        rows_at(&f, &models, "restore", "office-gateway", "pi-work")
    });
    failure(&run(&mut launch(&f, PROFILE, &f.sandbox.0)));
    recovery(&f, "interrupted");
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_selection(
        &run(&mut launch(&f, PROFILE, &f.sandbox.0)),
        &f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-work",
        &[],
    );
    recovery(&f, "none");
    refuse_restore(&f);
}

fn publish_model(f: &Fixture, model: &str) {
    set_selection(f, model);
    success(&f.manage(&["apply", PROFILE]));
}

fn explicit_fixture() -> Fixture {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    publish_model(&f, "work");
    f
}

fn assert_restored_work(f: &Fixture) {
    let cwd = &f.sandbox.0;
    assert_selection(
        &run(&mut launch(f, PROFILE, cwd)),
        f,
        PROFILE,
        cwd,
        "office-gateway",
        "pi-work",
        &[],
    );
    recovery(f, "none");
    refuse_restore(f);
}

fn contains_receipt(value: &Value, receipt: &Value) -> bool {
    value == receipt
        || match value {
            Value::Object(fields) => fields
                .values()
                .any(|field| contains_receipt(field, receipt)),
            Value::Array(items) => items.iter().any(|item| contains_receipt(item, receipt)),
            _ => false,
        }
}

fn interrupt_native_restore(f: &Fixture, recorded: bool) -> PathBuf {
    let root = f.data.join(ROOT);
    let models = root.join("models.json");
    let original = fs::read(&models).unwrap();
    let mut stage = None;
    // Identify the new staged rows and their receipt from the actual transaction.
    // Temporary filenames and receipt field placement can vary between attempts.
    interrupt_at(&mut management(f, RESTORE), || {
        let owner = owner_record(f).unwrap();
        if !owner["transaction"].is_object() || fs::read(&models).unwrap() != original {
            return false;
        }
        stage = fs::read_dir(&root).unwrap().find_map(|file| {
            let file = file.unwrap();
            let path = file.path();
            if path == models || !file.file_type().unwrap().is_file() {
                return None;
            }
            let staged: Value = serde_json::from_slice(&fs::read(&path).unwrap()).ok()?;
            let is_target = staged["providers"]["office-gateway"]["models"][0]["id"] == "pi-work";
            (is_target && contains_receipt(&owner, &file_receipt(&path)) == recorded)
                .then_some(path)
        });
        stage.is_some()
    });
    stage.unwrap()
}

#[test]
fn retry_preserves_an_unreceipted_stage_during_active_restore() {
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let stage = interrupt_native_restore(&f, false);
    let before = snapshot(&stage);
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_eq!(snapshot(&stage), before);
    assert_restored_work(&f);
}

#[test]
fn retry_preserves_an_unreceipted_stage_when_reversing_an_interrupted_apply() {
    let f = explicit_fixture();
    set_selection(&f, "fast");
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(&mut management(&f, &["apply", PROFILE]), || {
        rows_at(&f, &models, "apply", "office-gateway", "pi-fast")
    });
    let stage = interrupt_native_restore(&f, false);
    let before = snapshot(&stage);
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_eq!(snapshot(&stage), before);
    assert_restored_work(&f);
}

#[test]
fn retry_merges_unrelated_native_edits_after_the_stage_receipt() {
    let f = explicit_fixture();
    publish_model(&f, "fast");
    interrupt_native_restore(&f, true);
    let models = f.data.join(ROOT).join("models.json");
    let mut updated = read_json(&models);
    updated["providers"]["unrelated"] = json!({"models": [{"id": "user-model"}]});
    write_json(&models, &updated);
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_eq!(
        read_json(&models)["providers"]["unrelated"],
        updated["providers"]["unrelated"]
    );
    assert_restored_work(&f);
}

#[test]
fn interrupted_restore_refuses_a_byte_identical_replacement_of_the_locator() {
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(&mut management(&f, RESTORE), || {
        rows_at(&f, &models, "restore", "office-gateway", "pi-work")
    });
    let locator = f.bin.join(LOCATOR);
    let saved = f.sandbox.join("original locator");
    fs::rename(&locator, &saved).unwrap();
    fs::copy(&saved, &locator).unwrap();
    assert_eq!(fs::read(&locator).unwrap(), fs::read(&saved).unwrap());
    assert_ne!(file_receipt(&locator), file_receipt(&saved));
    for args in [RESTORE_PREVIEW, RESTORE] {
        let diagnostic = assert_rejected(&f, management(&f, args));
        assert!(diagnostic.contains("locator"), "{diagnostic}");
    }
    fs::rename(saved, locator).unwrap();
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_restored_work(&f);
}

#[test]
fn interrupted_restore_rejects_a_replacement_root_before_reading_its_native_files() {
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let root = f.data.join(ROOT);
    let models = root.join("models.json");
    interrupt_at(&mut management(&f, RESTORE), || {
        rows_at(&f, &models, "restore", "office-gateway", "pi-work")
    });
    let saved = f.sandbox.join("original native root");
    fs::rename(&root, &saved).unwrap();
    native_state(&f.data);
    // Preserve the model receipt so only the root identity can stop access.
    fs::hard_link(saved.join("models.json"), &models).unwrap();
    assert_ne!(file_receipt(&root), file_receipt(&saved));
    let files = [
        models,
        root.join("auth.json"),
        f.config.join("secrets.toml"),
    ];
    let before = snapshot(&f.sandbox.0);
    for args in [RESTORE_PREVIEW, RESTORE] {
        let watch = watch_reads(&files);
        let output = f.manage(args);
        assert_unread(&watch);
        failure(&output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let diagnostic = message(&output);
        assert!(diagnostic.contains("root"), "{diagnostic}");
        assert_eq!(snapshot(&f.sandbox.0), before);
    }
    fs::rename(&root, f.sandbox.join("replacement native root")).unwrap();
    fs::rename(saved, root).unwrap();
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_restored_work(&f);
}

#[test]
fn restarting_interrupted_unregistration_cannot_restore_the_project() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    interrupt_at(
        management(&f, &["clean", PROFILE])
            .arg("--project")
            .arg(&cwd),
        || pending(&f, "unregister") && !compiled.exists(),
    );
    recovery(&f, "cleaning");
    refuse_restore(&f);
    let before = snapshot(&f.sandbox.0);
    success(&project(&f, &["clean", PROFILE, "--dry-run"], &cwd));
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&compiled);
    assert_model(&f, PROFILE, &cwd, "pi-work");
    refuse_restore(&f);
}

#[test]
fn followup_interrupted_env_update_rolls_back_without_reviving_pruned_generation() {
    use super::followup::{PendingAssets, asset_tokens};

    let state = PendingAssets::new(false);
    let f = &state.f;
    let replacement = state.clear_conflict();
    let replacement_before = snapshot(&replacement);
    let saved_spec = fs::read(f.data.join(SPEC)).unwrap();
    let record = owner_record(f).unwrap();
    let token = record["backup"]["token"].as_str().unwrap();
    let backup_path = backup(f).join(format!("{token}.json"));
    let saved_backup = snapshot(&backup_path);
    state.update_env();

    interrupt_at(&mut management(f, &["apply", PROFILE]), || {
        pending(f, "apply")
            && fs::read(f.data.join(SPEC)).is_ok_and(|current| current != saved_spec)
    });
    preview_restore(f);
    success(&f.manage(RESTORE));
    state.assert_g3_active();
    assert_eq!(fs::read(f.data.join(SPEC)).unwrap(), saved_spec);
    assert_eq!(snapshot(&backup_path), saved_backup);
    assert_eq!(snapshot(&replacement), replacement_before);
    refuse_restore(f);
    assert_eq!(asset_tokens(&owner_record(f).unwrap()), state.tokens[1..]);
}

#[test]
fn followup_interrupted_project_unregistration_snapshots_only_retained_assets() {
    use super::followup::{PendingAssets, asset_tokens};

    let state = PendingAssets::new(true);
    let f = &state.f;
    let replacement = state.clear_conflict();
    let replacement_before = snapshot(&replacement);
    let compiled = overlay(f, PROFILE, &state.cwd);
    let before = snapshot(&f.sandbox.0);
    let preview = project(f, &["clean", PROFILE, "--dry-run", "--json"], &state.cwd);
    let preview = json_report(&preview, "clean", 0, true);
    assert_eq!(preview["profiles"][0]["project_paths"], json!([compiled]));
    assert_eq!(snapshot(&f.sandbox.0), before);

    let previous = owner_record(f).unwrap();
    let token = previous["backup"]["token"].as_str().unwrap();
    let backup_path = backup(f).join(format!("{token}.json"));
    let saved_backup = snapshot(&backup_path);
    let mut command = management(f, &["clean", PROFILE]);
    command.arg("--project").arg(&state.cwd);
    interrupt_at(&mut command, || {
        pending(f, "unregister") && !compiled.exists()
    });
    let record = owner_record(f).unwrap();
    let token = record["transaction"]["before"]["token"].as_str().unwrap();
    let predecessor = read_json(
        &f.data
            .join(OWNER)
            .with_file_name(format!(".before-{token}.json")),
    );
    refuse_restore(f);
    success(&project(f, &["clean", PROFILE], &state.cwd));
    absent(&compiled);
    assert!(read_json(&f.data.join(SPEC))["projects"].is_null());
    state.assert_g3_active();
    assert_eq!(snapshot(&replacement), replacement_before);
    assert_eq!(snapshot(&backup_path), saved_backup);
    refuse_restore(f);
    assert_eq!(asset_tokens(&owner_record(f).unwrap()), state.tokens[1..]);
    assert_eq!(asset_tokens(&predecessor["owner"]), state.tokens[1..]);
}

fn assert_no_clean_loop(f: &Fixture, project_dir: Option<&Path>) {
    let before = snapshot(&f.sandbox.0);
    let check_text = |args: &[&str]| {
        let out = f.manage(args);
        failure(&out);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        let lower = stderr.to_ascii_lowercase();
        assert!(
            !lower.contains(&format!("clean {PROFILE}")),
            "{args:?}: {stderr}"
        );
        assert!(!lower.contains("--restore"), "{args:?}: {stderr}");
        assert!(
            lower.contains("preserve")
                && (lower.contains("snapshot") || lower.contains("separate profile")),
            "{args:?}: {stderr}"
        );
    };

    // Bare list skips snapshots and never points to clean.
    let list_json = json_report(&f.manage(&["show", "--json"]), "list", 0, false);
    let list_issues = list_json["issues"].as_array().unwrap();
    assert!(
        list_issues
            .iter()
            .any(|issue| issue["code"] == "publication_invalid"),
        "{list_json}"
    );
    for issue in list_issues {
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{list_json}");
        assert!(
            remedy.contains("preserve") && remedy.contains("show"),
            "{list_json}"
        );
    }
    let list_text = f.manage(&["show"]);
    success(&list_text);
    let list_out = String::from_utf8(list_text.stdout).unwrap();
    assert!(
        !list_out.contains(&format!("clean {PROFILE}")),
        "{list_out}"
    );
    assert!(
        list_out.to_ascii_lowercase().contains("preserve"),
        "{list_out}"
    );

    check_text(&["show", PROFILE]);
    check_text(&["apply", PROFILE, "--dry-run"]);
    check_text(&["apply", PROFILE]);
    check_text(&["apply", PROFILE, "--restore", "--dry-run"]);
    check_text(&["apply", PROFILE, "--restore"]);
    check_text(&["clean", PROFILE, "--dry-run"]);
    check_text(&["clean", PROFILE]);

    let json = json_report(&f.manage(&["show", PROFILE, "--json"]), "show", 1, false);
    assert_eq!(json["profiles"][0]["recovery"], "unknown", "{json}");
    let issues = json["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|issue| issue["code"] == "recovery_unavailable"),
        "{json}"
    );
    for issue in issues {
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{json}");
        assert!(!remedy.contains("--restore"), "{json}");
        assert!(remedy.contains("preserve"), "{json}");
    }

    for (args, command, dry_run) in [
        (
            &["apply", PROFILE, "--dry-run", "--json"][..],
            "apply",
            true,
        ),
        (&["apply", PROFILE, "--json"][..], "apply", false),
        (
            &["apply", PROFILE, "--restore", "--dry-run", "--json"][..],
            "apply",
            true,
        ),
        (
            &["apply", PROFILE, "--restore", "--json"][..],
            "apply",
            false,
        ),
        (
            &["clean", PROFILE, "--dry-run", "--json"][..],
            "clean",
            true,
        ),
        (&["clean", PROFILE, "--json"][..], "clean", false),
    ] {
        let doc = json_report(&f.manage(args), command, 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "recovery_unavailable")
            .unwrap_or_else(|| panic!("expected recovery_unavailable for {args:?}: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
        assert!(remedy.contains("preserve"), "{doc}");
    }

    if let Some(dir) = project_dir {
        for (dry_run, args) in [
            (true, &["clean", PROFILE, "--dry-run"][..]),
            (false, &["clean", PROFILE][..]),
        ] {
            let text = project(f, args, dir);
            failure(&text);
            let stderr = String::from_utf8(text.stderr).unwrap();
            let lower = stderr.to_ascii_lowercase();
            assert!(!lower.contains(&format!("clean {PROFILE}")), "{stderr}");
            assert!(lower.contains("preserve"), "{stderr}");
            let mut json_args = args.to_vec();
            json_args.push("--json");
            let doc = json_report(&project(f, &json_args, dir), "clean", 1, dry_run);
            let issue = doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "recovery_unavailable")
                .unwrap_or_else(|| panic!("expected recovery_unavailable: {doc}"));
            let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
            assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
            assert!(remedy.contains("preserve"), "{doc}");
        }
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
}

#[test]
fn interrupted_v2_transactions_with_missing_snapshots_do_not_loop_to_clean() {
    // 1. Interrupted Apply: losing older backup still allows rollback; losing tx.before stops cleanly.
    let f = explicit_fixture();
    publish_model(&f, "fast");
    set_selection(&f, "review");
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(
        management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY),
        || rows_at(&f, &models, "apply", "lab-gateway", "pi-review"),
    );
    let record = owner_record(&f).unwrap();
    let older = backup(&f).join(format!(
        "{}.json",
        record["backup"]["token"].as_str().unwrap()
    ));
    let saved_older = f.sandbox.join("saved older backup");
    fs::rename(&older, &saved_older).unwrap();
    recovery(&f, "interrupted");

    let before_path = backup(&f).join(format!(
        "{}.json",
        record["transaction"]["before"]["token"].as_str().unwrap()
    ));
    let saved_before = f.sandbox.join("saved apply before");
    fs::rename(&before_path, &saved_before).unwrap();
    assert_no_clean_loop(&f, Some(&f.sandbox.0));
    fs::rename(&saved_before, &before_path).unwrap();
    success(&f.manage(RESTORE));
    assert_selection(
        &run(&mut launch(&f, PROFILE, &f.sandbox.0)),
        &f,
        PROFILE,
        &f.sandbox.0,
        "office-gateway",
        "pi-fast",
        &[],
    );

    // 2. Interrupted Restore: missing backup target stops cleanly without clean loop.
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let models = f.data.join(ROOT).join("models.json");
    interrupt_at(&mut management(&f, RESTORE), || {
        rows_at(&f, &models, "restore", "office-gateway", "pi-work")
    });
    let record = owner_record(&f).unwrap();
    let target = backup(&f).join(format!(
        "{}.json",
        record["backup"]["token"].as_str().unwrap()
    ));
    let saved_target = f.sandbox.join("saved restore backup");
    fs::rename(&target, &saved_target).unwrap();
    assert_no_clean_loop(&f, None);
    fs::rename(&saved_target, &target).unwrap();
    success(&f.manage(RESTORE));
    assert_restored_work(&f);

    // 3. Interrupted Unregister: missing local .before OR missing owner.backup stops cleanly.
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    interrupt_at(
        management(&f, &["clean", PROFILE])
            .arg("--project")
            .arg(&cwd),
        || pending(&f, "unregister") && !compiled.exists(),
    );
    let record = owner_record(&f).unwrap();
    let local_before = f.data.join(OWNER).with_file_name(format!(
        ".before-{}.json",
        record["transaction"]["before"]["token"].as_str().unwrap()
    ));
    let old_backup = backup(&f).join(format!(
        "{}.json",
        record["backup"]["token"].as_str().unwrap()
    ));
    let saved_local = f.sandbox.join("saved local before");
    fs::rename(&local_before, &saved_local).unwrap();
    assert_no_clean_loop(&f, Some(&cwd));
    fs::rename(&saved_local, &local_before).unwrap();

    let saved_backup = f.sandbox.join("saved unregister backup");
    fs::rename(&old_backup, &saved_backup).unwrap();
    // Byte-identical replacement of owner.backup AND wrong --project directory must still report recovery_unavailable.
    fs::copy(&saved_backup, &old_backup).unwrap();
    let other_dir = f.sandbox.join("other checkout");
    fs::create_dir(&other_dir).unwrap();
    assert_no_clean_loop(&f, Some(&other_dir));
    fs::remove_file(&old_backup).unwrap();
    assert_no_clean_loop(&f, Some(&cwd));
    assert_no_clean_loop(&f, Some(&other_dir));
    fs::rename(&saved_backup, &old_backup).unwrap();
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&compiled);
}

#[test]
fn interrupted_restore_resume_blocks_when_retained_overlay_is_replaced() {
    let f = fixture();
    let cwd_a = f.sandbox.join("project alpha");
    let cwd_b = f.sandbox.join("project beta");
    provision_project(&f, &cwd_a);
    write(
        &cwd_b.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd_a));
    success(&project(&f, &["apply", PROFILE], &cwd_b));

    let overlay_a = overlay(&f, PROFILE, &cwd_a);
    let overlay_b = overlay(&f, PROFILE, &cwd_b);
    let spec_before = file_receipt(&f.data.join(SPEC));
    interrupt_at(&mut management(&f, RESTORE), || {
        pending(&f, "restore") && file_receipt(&f.data.join(SPEC)) != spec_before
    });
    assert!(
        owner_record(&f).unwrap()["outputs"]["spec"].is_object(),
        "{:?}",
        owner_record(&f)
    );

    let original_a = f.sandbox.join("original retained overlay");
    fs::rename(&overlay_a, &original_a).unwrap();
    fs::copy(&original_a, &overlay_a).unwrap();

    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [
        (
            true,
            &["apply", PROFILE, "--restore", "--dry-run", "--json"][..],
        ),
        (false, &["apply", PROFILE, "--restore", "--json"][..]),
    ] {
        let doc = json_report(&f.manage(args), "apply", 1, dry_run);
        assert!(
            doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == "project_conflict"),
            "{doc}"
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);

    fs::remove_file(&overlay_a).unwrap();
    fs::rename(&original_a, &overlay_a).unwrap();
    success(&f.manage(RESTORE));
    absent(&overlay_b);
    assert!(overlay_a.is_file());
}

#[test]
fn interrupted_native_restore_edited_models_does_not_suggest_clean() {
    for remove_row in [false, true] {
        let f = explicit_fixture();
        publish_model(&f, "fast");
        let _stage = interrupt_native_restore(&f, true);
        let models = f.data.join(ROOT).join("models.json");
        let mut live = read_json(&models);
        if remove_row {
            live["providers"]
                .as_object_mut()
                .unwrap()
                .remove("office-gateway");
        } else {
            live["providers"]["office-gateway"]["baseUrl"] = json!("https://tampered.invalid/v1");
        }
        write_json(&models, &live);

        let before = snapshot(&f.sandbox.0);
        for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
            let text = f.manage(args);
            failure(&text);
            let stderr = String::from_utf8(text.stderr).unwrap();
            let lower = stderr.to_ascii_lowercase();
            assert!(!lower.contains(&format!("clean {PROFILE}")), "{stderr}");
            assert!(
                lower.contains("preserve") && lower.contains("models.json"),
                "{stderr}"
            );
            let mut json_args = args.to_vec();
            json_args.push("--json");
            let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
            let issue = doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "native_conflict")
                .unwrap_or_else(|| panic!("expected native_conflict: {doc}"));
            let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
            assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
            assert!(
                remedy.contains("preserve") && remedy.contains("models.json"),
                "{doc}"
            );
        }
        assert_eq!(snapshot(&f.sandbox.0), before);
    }
}

#[test]
fn early_interrupted_restore_edited_or_missing_models_does_not_suggest_clean() {
    for remove_row in [false, true] {
        let f = explicit_fixture();
        publish_model(&f, "fast");
        interrupt_at(&mut management(&f, RESTORE), || {
            pending(&f, "restore")
                && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_null())
        });
        assert!(owner_record(&f).unwrap()["outputs"]["spec"].is_null());

        let models = f.data.join(ROOT).join("models.json");
        let mut live = read_json(&models);
        if remove_row {
            live["providers"]
                .as_object_mut()
                .unwrap()
                .remove("office-gateway");
        } else {
            live["providers"]["office-gateway"]["baseUrl"] = json!("https://tampered.invalid/v1");
        }
        write_json(&models, &live);

        let before = snapshot(&f.sandbox.0);
        for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
            let text = f.manage(args);
            failure(&text);
            let stderr = String::from_utf8(text.stderr).unwrap();
            let lower = stderr.to_ascii_lowercase();
            assert!(!lower.contains(&format!("clean {PROFILE}")), "{stderr}");
            assert!(
                lower.contains("preserve") && lower.contains("models.json"),
                "{stderr}"
            );
            let mut json_args = args.to_vec();
            json_args.push("--json");
            let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
            let issue = doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "native_conflict")
                .unwrap_or_else(|| panic!("expected native_conflict: {doc}"));
            let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
            assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
            assert!(
                remedy.contains("preserve") && remedy.contains("models.json"),
                "{doc}"
            );
        }
        assert_eq!(snapshot(&f.sandbox.0), before);
    }
}

fn assert_absent_overlay_remedy(text: &str, context: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("aside")
            && lower.contains("absent")
            && !lower.contains("restore the original"),
        "{context}: {text}"
    );
}

fn assert_restore_overlay_remedy(text: &str, context: &str) {
    let lower = text.to_ascii_lowercase();
    assert!(
        lower.contains("preserve")
            && lower.contains("restore")
            && lower.contains("identity")
            && !lower.contains("leave the path absent"),
        "{context}: {text}"
    );
}

#[test]
fn interrupted_unregister_of_missing_overlay_rejects_reoccupied_slot() {
    for early in [true, false] {
        let f = fixture();
        let cwd = f.sandbox.join("registered checkout");
        provision_project(&f, &cwd);
        success(&project(&f, &["apply", PROFILE], &cwd));
        write(
            &cwd.join(".pryce.toml"),
            "[profiles.pi-work]\nmodel = 'work'\n",
        );
        success(&project(&f, &["apply", PROFILE], &cwd));
        let compiled = overlay(&f, PROFILE, &cwd);
        let saved = f.sandbox.join("saved orig overlay");
        fs::rename(&compiled, &saved).unwrap();
        absent(&compiled);

        interrupt_at(
            management(&f, &["clean", PROFILE])
                .arg("--project")
                .arg(&cwd),
            || {
                pending(&f, "unregister")
                    && owner_record(&f).is_some_and(|owner| {
                        if early {
                            owner["outputs"]["spec"].is_null()
                        } else {
                            owner["outputs"]["spec"].is_object()
                        }
                    })
            },
        );
        assert_eq!(
            owner_record(&f).unwrap()["outputs"]["spec"].is_null(),
            early
        );

        // Put back the original overlay (same inode!) on early, or a fresh user file on late.
        if early {
            fs::rename(&saved, &compiled).unwrap();
        } else {
            write(&compiled, "user file occupying unregistered overlay\n");
        }
        let expected_bytes = fs::read(&compiled).unwrap();
        let before = snapshot(&f.sandbox.0);
        for (dry_run, text_args, json_args) in [
            (
                true,
                &["clean", PROFILE, "--dry-run"][..],
                &["clean", PROFILE, "--dry-run", "--json"][..],
            ),
            (
                false,
                &["clean", PROFILE][..],
                &["clean", PROFILE, "--json"][..],
            ),
        ] {
            let text = project(&f, text_args, &cwd);
            failure(&text);
            let stderr = String::from_utf8(text.stderr).unwrap();
            assert_absent_overlay_remedy(&stderr, &format!("early={early} dry_run={dry_run} text"));
            let doc = json_report(&project(&f, json_args, &cwd), "clean", 1, dry_run);
            let issue = doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "project_conflict")
                .unwrap_or_else(|| panic!("early={early}: {doc}"));
            assert_absent_overlay_remedy(
                issue["remedy"].as_str().unwrap(),
                &format!("early={early} dry_run={dry_run} json"),
            );
        }
        assert_eq!(snapshot(&f.sandbox.0), before);
        assert_eq!(fs::read(&compiled).unwrap(), expected_bytes);

        // Following the remedy (moving the occupying file aside so the path stays absent) succeeds.
        fs::remove_file(&compiled).unwrap();
        success(&project(&f, &["clean", PROFILE], &cwd));
        absent(&compiled);
        assert!(read_json(&f.data.join(SPEC))["projects"].is_null());
    }
}

#[test]
fn early_interrupted_unregister_present_overlay_requires_original_identity() {
    for removed in [true, false] {
        let f = fixture();
        let cwd = f.sandbox.join("present unreg checkout");
        provision_project(&f, &cwd);
        success(&project(&f, &["apply", PROFILE], &cwd));
        let compiled = overlay(&f, PROFILE, &cwd);

        interrupt_at(
            management(&f, &["clean", PROFILE])
                .arg("--project")
                .arg(&cwd),
            || {
                pending(&f, "unregister")
                    && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_null())
            },
        );
        assert!(owner_record(&f).unwrap()["outputs"]["spec"].is_null());

        let saved = f.sandbox.join("saved present overlay");
        fs::rename(&compiled, &saved).unwrap();
        if !removed {
            fs::copy(&saved, &compiled).unwrap();
        }
        let before = snapshot(&f.sandbox.0);
        for (dry_run, text_args, json_args) in [
            (
                true,
                &["clean", PROFILE, "--dry-run"][..],
                &["clean", PROFILE, "--dry-run", "--json"][..],
            ),
            (
                false,
                &["clean", PROFILE][..],
                &["clean", PROFILE, "--json"][..],
            ),
        ] {
            let text = project(&f, text_args, &cwd);
            failure(&text);
            let stderr = String::from_utf8(text.stderr).unwrap();
            assert_restore_overlay_remedy(
                &stderr,
                &format!("removed={removed} dry_run={dry_run} text"),
            );
            let doc = json_report(&project(&f, json_args, &cwd), "clean", 1, dry_run);
            let issue = doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "project_conflict")
                .unwrap_or_else(|| panic!("removed={removed}: {doc}"));
            assert_restore_overlay_remedy(
                issue["remedy"].as_str().unwrap(),
                &format!("removed={removed} dry_run={dry_run} json"),
            );
        }
        assert_eq!(snapshot(&f.sandbox.0), before);

        // Following the remedy (restoring the original registered file and identity) succeeds.
        if !removed {
            fs::remove_file(&compiled).unwrap();
        }
        fs::rename(&saved, &compiled).unwrap();
        success(&project(&f, &["clean", PROFILE], &cwd));
        absent(&compiled);
        assert!(read_json(&f.data.join(SPEC))["projects"].is_null());
    }
}

#[test]
fn early_interrupted_restore_rejects_reclaimed_missing_overlay() {
    let f = fixture();
    let cwd = f.sandbox.join("restore missing overlay");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    let saved = f.sandbox.join("saved work overlay");
    let work_bytes = fs::read(&compiled).unwrap();
    let work_receipt = file_receipt(&compiled);
    fs::rename(&compiled, &saved).unwrap();
    absent(&compiled);

    interrupt_at(&mut management(&f, RESTORE), || {
        pending(&f, "restore")
            && owner_record(&f).is_some_and(|owner| {
                owner["outputs"]["spec"].is_null()
                    && owner["expected"]["projects"]
                        .as_object()
                        .unwrap()
                        .values()
                        .all(|project| project["receipt"].is_null())
            })
    });
    assert!(owner_record(&f).unwrap()["outputs"]["spec"].is_null());

    // Move the original work overlay back with its exact original inode before retrying restore.
    fs::rename(&saved, &compiled).unwrap();
    assert_eq!(file_receipt(&compiled), work_receipt);
    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
        let text = f.manage(args);
        failure(&text);
        let stderr = String::from_utf8(text.stderr).unwrap();
        assert_absent_overlay_remedy(&stderr, &format!("restore dry_run={dry_run} text"));
        let mut json_args = args.to_vec();
        json_args.push("--json");
        let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "project_conflict")
            .unwrap_or_else(|| panic!("expected project_conflict: {doc}"));
        assert_absent_overlay_remedy(
            issue["remedy"].as_str().unwrap(),
            &format!("restore dry_run={dry_run} json"),
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(fs::read(&compiled).unwrap(), work_bytes);
    assert_eq!(file_receipt(&compiled), work_receipt);

    // Following the remedy (moving the occupying file aside) completes restore back to 'fast'.
    fs::rename(&compiled, &saved).unwrap();
    success(&f.manage(RESTORE));
    assert_eq!(read_json(&compiled)["selection"], "fast");
}

#[test]
fn late_interrupted_restore_replaced_published_overlay_requires_original_identity() {
    let f = fixture();
    let cwd = f.sandbox.join("late restore missing overlay");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    fs::remove_file(&compiled).unwrap();
    absent(&compiled);

    // Interrupt restore after the new 'fast' overlay has already been published from its stage path.
    interrupt_at(&mut management(&f, RESTORE), || {
        pending(&f, "restore")
            && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_object())
            && compiled.exists()
    });
    assert!(owner_record(&f).unwrap()["outputs"]["spec"].is_object());
    assert_eq!(read_json(&compiled)["selection"], "fast");

    // Replace the published overlay with a byte-identical, different-inode copy.
    let saved = f.sandbox.join("saved published fast overlay");
    fs::rename(&compiled, &saved).unwrap();
    fs::copy(&saved, &compiled).unwrap();
    assert_ne!(file_receipt(&compiled), file_receipt(&saved));

    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
        let text = f.manage(args);
        failure(&text);
        let stderr = String::from_utf8(text.stderr).unwrap();
        assert_restore_overlay_remedy(&stderr, &format!("late restore dry_run={dry_run} text"));
        let mut json_args = args.to_vec();
        json_args.push("--json");
        let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "project_conflict")
            .unwrap_or_else(|| panic!("expected project_conflict: {doc}"));
        assert_restore_overlay_remedy(
            issue["remedy"].as_str().unwrap(),
            &format!("late restore dry_run={dry_run} json"),
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);

    // Following the remedy (restoring the original registered file and identity) completes restore.
    fs::remove_file(&compiled).unwrap();
    fs::rename(&saved, &compiled).unwrap();
    success(&f.manage(RESTORE));
    assert_eq!(read_json(&compiled)["selection"], "fast");
}

#[test]
fn interrupted_unregister_reports_conflicting_other_project_path() {
    for early in [true, false] {
        let f = fixture();
        let a = f.sandbox.join("alpha");
        let b = f.sandbox.join("beta");
        provision_project(&f, &a);
        provision_project(&f, &b);
        success(&project(&f, &["apply", PROFILE], &a));
        success(&project(&f, &["apply", PROFILE], &b));
        let overlay_a = overlay(&f, PROFILE, &a);

        interrupt_at(
            management(&f, &["clean", PROFILE]).arg("--project").arg(&b),
            || {
                pending(&f, "unregister")
                    && owner_record(&f).is_some_and(|owner| {
                        if early {
                            owner["outputs"]["spec"].is_null()
                        } else {
                            owner["outputs"]["spec"].is_object()
                        }
                    })
            },
        );

        let saved_a = f.sandbox.join("saved alpha overlay");
        fs::rename(&overlay_a, &saved_a).unwrap();
        fs::copy(&saved_a, &overlay_a).unwrap();
        let before = snapshot(&f.sandbox.0);
        for (dry_run, args) in [
            (true, &["clean", PROFILE, "--dry-run", "--json"][..]),
            (false, &["clean", PROFILE, "--json"][..]),
        ] {
            let doc = json_report(&project(&f, args, &b), "clean", 1, dry_run);
            assert_eq!(
                doc["profiles"][0]["project_paths"],
                json!([overlay_a]),
                "early={early} dry_run={dry_run}: {doc}"
            );
            assert!(
                doc["issues"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|issue| issue["code"] == "project_conflict"),
                "early={early}: {doc}"
            );
        }
        assert_eq!(snapshot(&f.sandbox.0), before);

        fs::remove_file(&overlay_a).unwrap();
        fs::rename(&saved_a, &overlay_a).unwrap();
        success(&project(&f, &["clean", PROFILE], &b));
        absent(&overlay(&f, PROFILE, &b));
    }
}

#[test]
fn early_interrupted_restore_checks_root_and_outputs_before_reading_models() {
    // 1. Replacement native root at outputs.spec == null must fail with ownership_conflict and zero models.json reads.
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let root = f.data.join(ROOT);
    let models = root.join("models.json");
    interrupt_at(&mut management(&f, RESTORE), || {
        pending(&f, "restore")
            && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_null())
    });
    let saved_root = f.sandbox.join("early orig root");
    fs::rename(&root, &saved_root).unwrap();
    native_state(&f.data);
    write(&models, "not valid json\n");
    assert_ne!(file_receipt(&root), file_receipt(&saved_root));
    let files = [
        models.clone(),
        root.join("auth.json"),
        f.config.join("secrets.toml"),
    ];
    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [
        (
            true,
            &["apply", PROFILE, "--restore", "--dry-run", "--json"][..],
        ),
        (false, &["apply", PROFILE, "--restore", "--json"][..]),
    ] {
        let watch = watch_reads(&files);
        let doc = json_report(&f.manage(args), "apply", 1, dry_run);
        assert_unread(&watch);
        assert!(
            doc["issues"]
                .as_array()
                .unwrap()
                .iter()
                .any(|issue| issue["code"] == "ownership_conflict"),
            "{doc}"
        );
        assert_eq!(snapshot(&f.sandbox.0), before);
    }
    fs::rename(&root, f.sandbox.join("early foreign root")).unwrap();
    fs::rename(&saved_root, &root).unwrap();

    // 2. Replaced locator at outputs.spec == null must report RecoveryConflict without suggesting clean.
    let locator = f.bin.join(LOCATOR);
    let saved_locator = f.sandbox.join("early orig locator");
    fs::rename(&locator, &saved_locator).unwrap();
    fs::copy(&saved_locator, &locator).unwrap();
    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
        let text = f.manage(args);
        failure(&text);
        let stderr = String::from_utf8(text.stderr).unwrap();
        assert!(!stderr.contains(&format!("clean {PROFILE}")), "{stderr}");
        let mut json_args = args.to_vec();
        json_args.push("--json");
        let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "publication_invalid")
            .unwrap_or_else(|| panic!("expected publication_invalid: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
        assert!(
            remedy.contains("preserve") && remedy.contains("restore"),
            "{doc}"
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
    fs::remove_file(&locator).unwrap();
    fs::rename(&saved_locator, &locator).unwrap();
    success(&f.manage(RESTORE));
    assert_restored_work(&f);

    // 3. Early interrupted Unregister with replaced locator also reports RecoveryConflict without clean loop.
    let f = fixture();
    let cwd = f.sandbox.join("early unreg checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    interrupt_at(
        management(&f, &["clean", PROFILE])
            .arg("--project")
            .arg(&cwd),
        || {
            pending(&f, "unregister")
                && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_null())
        },
    );
    let locator = f.bin.join(LOCATOR);
    let saved_locator = f.sandbox.join("early unreg locator");
    fs::rename(&locator, &saved_locator).unwrap();
    fs::copy(&saved_locator, &locator).unwrap();
    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [
        (true, &["clean", PROFILE, "--dry-run", "--json"][..]),
        (false, &["clean", PROFILE, "--json"][..]),
    ] {
        let doc = json_report(&project(&f, args, &cwd), "clean", 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "publication_invalid")
            .unwrap_or_else(|| panic!("expected publication_invalid: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
        assert!(
            remedy.contains("preserve") && remedy.contains("restore"),
            "{doc}"
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
    fs::remove_file(&locator).unwrap();
    fs::rename(&saved_locator, &locator).unwrap();
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&overlay(&f, PROFILE, &cwd));
}

#[test]
fn early_interrupted_restore_refuses_reclaimed_missing_native_row() {
    // Publish pure native first, then explicit provider X, delete X, interrupt restore at outputs.spec == null,
    // then put byte-identical X back in models.json. Resume must refuse with native_conflict and zero writes.
    let f = fixture();
    success(&f.manage(&["apply", PROFILE]));
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let models = f.data.join(ROOT).join("models.json");
    let original_models = fs::read(&models).unwrap();
    write(&models, r#"{"providers":{}}"#);

    interrupt_at(&mut management(&f, RESTORE), || {
        pending(&f, "restore")
            && owner_record(&f).is_some_and(|owner| owner["outputs"]["spec"].is_null())
    });
    assert!(owner_record(&f).unwrap()["outputs"]["spec"].is_null());

    // Re-insert byte-identical managed row X while restore is interrupted.
    write(&models, &original_models);
    let before = snapshot(&f.sandbox.0);
    for (dry_run, args) in [(true, RESTORE_PREVIEW), (false, RESTORE)] {
        let text = f.manage(args);
        failure(&text);
        let stderr = String::from_utf8(text.stderr).unwrap();
        assert!(!stderr.contains(&format!("clean {PROFILE}")), "{stderr}");
        let mut json_args = args.to_vec();
        json_args.push("--json");
        let doc = json_report(&f.manage(&json_args), "apply", 1, dry_run);
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "native_conflict")
            .unwrap_or_else(|| panic!("expected native_conflict: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(!remedy.contains(&format!("clean {PROFILE}")), "{doc}");
        assert!(
            remedy.contains("preserve") && remedy.contains("models.json"),
            "{doc}"
        );
    }
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(fs::read(&models).unwrap(), original_models);
}

#[test]
fn staged_models_receipt_conflict_and_ambiguous_delivery_report_native_conflict() {
    let f = explicit_fixture();
    publish_model(&f, "fast");
    let stage = interrupt_native_restore(&f, true);
    let saved = f.sandbox.join("saved staged models");
    fs::copy(&stage, &saved).unwrap();

    // Mutate staged models.json contents to trigger NativeReceipt::verify.
    write(&stage, "{\"providers\":{}}\n");
    let before = snapshot(&f.sandbox.0);
    for dry_run in [true, false] {
        let mut args = RESTORE.to_vec();
        args.push("--json");
        if dry_run {
            args.push("--dry-run");
        }
        let report = json_report(&f.manage(&args), "apply", 1, dry_run);
        assert_eq!(snapshot(&f.sandbox.0), before);
        let issue = report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "native_conflict")
            .unwrap_or_else(|| panic!("expected native_conflict: {report}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("models.json")
                && remedy.contains("preserve")
                && !remedy.contains("distinct pi provider id"),
            "{report}"
        );
    }

    // Replace staged models.json with a symlink to verify NativeReceipt classification.
    fs::remove_file(&stage).unwrap();
    symlink(&saved, &stage).unwrap();
    let before = snapshot(&f.sandbox.0);
    let link_report = json_report(
        &f.manage(&["apply", PROFILE, "--restore", "--dry-run", "--json"]),
        "apply",
        1,
        true,
    );
    assert_eq!(snapshot(&f.sandbox.0), before);
    let link_issue = link_report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == "native_conflict")
        .unwrap_or_else(|| panic!("expected native_conflict for symlink stage: {link_report}"));
    let link_remedy = link_issue["remedy"].as_str().unwrap().to_ascii_lowercase();
    assert!(
        link_remedy.contains("staged") && link_remedy.contains("preserve"),
        "{link_report}"
    );

    // Remove staged models.json while live models.json retains old inode to trigger pi::staged ambiguity.
    fs::remove_file(&stage).unwrap();
    let before = snapshot(&f.sandbox.0);
    let report = json_report(
        &f.manage(&["apply", PROFILE, "--restore", "--dry-run", "--json"]),
        "apply",
        1,
        true,
    );
    assert_eq!(snapshot(&f.sandbox.0), before);
    let issue = report["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["code"] == "native_conflict")
        .unwrap_or_else(|| panic!("expected native_conflict: {report}"));
    let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
    assert!(
        remedy.contains("models.json")
            && remedy.contains("preserve")
            && !remedy.contains("distinct pi provider id"),
        "{report}"
    );
    let _ = saved;
}
