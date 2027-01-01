use super::*;
use crate::m1_3::{Job, assert_unread, watch_reads};

#[path = "m1_5_recovery/interruption.rs"]
mod interruption;

const RESTORE: &[&str] = &["apply", PROFILE, "--restore"];
const RESTORE_PREVIEW: &[&str] = &["apply", PROFILE, "--restore", "--dry-run"];

fn recovery(f: &Fixture, expected: &str) {
    let before = snapshot(&f.sandbox.0);
    let output = f.manage(&["show", PROFILE, "--json"]);
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["profiles"][0]["name"], PROFILE, "{report}");
    assert_eq!(report["profiles"][0]["recovery"], expected, "{report}");
    assert_eq!(snapshot(&f.sandbox.0), before);
}

fn refuse_restore(f: &Fixture) {
    let before = snapshot(&f.sandbox.0);
    for args in [RESTORE_PREVIEW, RESTORE] {
        let output = f.manage(args);
        failure(&output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(snapshot(&f.sandbox.0), before, "{output:?}");
    }
}

fn preview_restore(f: &Fixture) -> String {
    let before = snapshot(&f.sandbox.0);
    let output = f.manage(RESTORE_PREVIEW);
    success(&output);
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(snapshot(&f.sandbox.0), before, "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn backup(f: &Fixture) -> PathBuf {
    f.data.join("compiled/backups/last").join(PROFILE)
}

#[test]
fn no_restore_target_before_or_after_the_first_successful_publication() {
    let f = fixture();
    refuse_restore(&f);
    success(&f.manage(&["apply", PROFILE]));
    recovery(&f, "none");
    refuse_restore(&f);
    success(&run(&mut launch(&f, PROFILE, &f.sandbox.0)));
}

#[test]
fn json_restore_without_a_target_reports_how_to_check_eligibility() {
    let f = fixture();
    let restore_reports = || {
        let before = snapshot(&f.sandbox.0);
        [false, true].map(|dry_run| {
            let mut args = RESTORE.to_vec();
            args.push("--json");
            if dry_run {
                args.push("--dry-run");
            }
            let output = f.manage(&args);
            let report = json_report(&output, "apply", 1, dry_run);
            assert_eq!(snapshot(&f.sandbox.0), before, "{args:?}");
            report
        })
    };
    let never_published = restore_reports();
    success(&f.manage(&["apply", PROFILE]));
    let first_publication = restore_reports();
    append(
        &f.config.join("config.local.toml"),
        "[env]\nEDITOR = 'fixture-editor'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    success(&f.manage(RESTORE));
    let after_restore = restore_reports();

    for (state, reports) in [
        ("after successful restore", after_restore),
        ("after first publication", first_publication),
        ("before first publication", never_published),
    ] {
        for report in reports {
            let issue = report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .find(|issue| issue["code"] == "recovery_unavailable")
                .unwrap_or_else(|| panic!("{state}: {report}"));
            assert_eq!(issue["severity"], "error", "{state}: {report}");
            let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
            assert!(
                remedy.contains("pryce show")
                    && ["eligib", "recover", "restor"]
                        .iter()
                        .any(|word| remedy.contains(word)),
                "{state}: {report}"
            );
        }
    }
}

#[test]
fn a_healthy_v1_publication_upgrades_only_on_a_material_change() {
    let f = fixture();
    let cwd = f.sandbox.join("legacy checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    let owner = f.data.join(OWNER);
    write_json(&owner, &v1_owner(&f));

    let before = snapshot(&f.sandbox.0);
    success(&project(&f, &["show", PROFILE], &cwd));
    success(&project(&f, &["apply", PROFILE, "--dry-run"], &cwd));
    success(&project(&f, &["apply", PROFILE], &cwd));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(read_json(&owner)["version"], 1);

    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    assert_eq!(read_json(&owner)["version"], 2);
    recovery(&f, "available");
    success(&f.manage(RESTORE));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    assert_eq!(read_json(&owner)["version"], 2);
    refuse_restore(&f);
}

#[test]
fn base_restore_uses_only_the_previous_success_and_preserves_user_state() {
    let f = fixture();
    let unbound = f.sandbox.0.as_path();
    configure_explicit(&f);
    let secret = private_store(&f, OFFICE_KEY);
    let select = |model| {
        write(
            &f.config.join(PROFILE_TOML),
            format!("host = 'pi'\n[settings]\nmodel = '{model}'\n"),
        );
        success(&run(
            management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY)
        ));
    };
    select("work");
    let root = native_state(&f.data);
    let models = root.join("models.json");
    select("fast");
    let prior_rows = read_json(&models)["providers"].clone();
    select("review");
    let output = run(launch(&f, PROFILE, unbound).env("LAB_API_KEY", LAB_KEY));
    assert_selection(
        &output,
        &f,
        PROFILE,
        unbound,
        "lab-gateway",
        "pi-review",
        &[],
    );

    let before = snapshot(&f.sandbox.0);
    success(&run(
        management(&f, &["apply", PROFILE]).env("LAB_API_KEY", LAB_KEY)
    ));
    assert_eq!(snapshot(&f.sandbox.0), before);
    recovery(&f, "available");

    let mut edited = read_json(&models);
    let custom = json!({"models": [{"id": "keep-this-user-model"}]});
    edited["providers"]["unmanaged"] = custom.clone();
    edited["extraInterfaceSettings"] = json!({"keep": true});
    write_json(&models, &edited);
    let native = ["auth.json", "settings.json", "sessions"]
        .map(|name| (root.join(name), snapshot(&root.join(name))));
    let sources = snapshot(&f.config);
    let watched = watch_reads(&[secret, root.join("auth.json")]);
    let output = f.manage(RESTORE_PREVIEW);
    success(&output);
    success(&f.manage(RESTORE));
    assert_unread(&watched);

    let output = run(&mut launch(&f, PROFILE, unbound));
    assert_selection(
        &output,
        &f,
        PROFILE,
        unbound,
        "office-gateway",
        "pi-fast",
        &[],
    );
    let restored = read_json(&models);
    assert_eq!(
        restored["providers"]["office-gateway"],
        prior_rows["office-gateway"]
    );
    assert!(
        restored["providers"].get("lab-gateway").is_none(),
        "{restored}"
    );
    assert_eq!(restored["providers"]["unmanaged"], custom);
    assert_eq!(
        restored["extraInterfaceSettings"],
        edited["extraInterfaceSettings"]
    );
    for (path, saved) in native {
        assert_eq!(snapshot(&path), saved, "{path:?}");
    }
    assert_eq!(snapshot(&f.config), sources);
    recovery(&f, "none");
    refuse_restore(&f);
}

#[test]
fn project_only_restore_rebuilds_the_indexed_overlay_and_leaves_another_profile_alone() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    success(&f.manage(&["init", OTHER, "--host", "pi"]));
    success(&f.manage(&["apply", OTHER]));
    let other = [
        f.data.join("profiles").join(OTHER),
        f.data.join("compiled/profiles").join(OTHER),
        f.data.join("roots").join(OTHER),
        f.bin.join(OTHER),
        f.bin.join(format!(".{OTHER}.pryce.json")),
    ]
    .map(|path| {
        let saved = snapshot(&path);
        (path, saved)
    });
    let project_source = cwd.join(".pryce.toml");
    write(&project_source, "[profiles.pi-work]\nmodel = 'work'\n");
    success(&project(&f, &["apply", PROFILE], &cwd));
    assert_model(&f, PROFILE, &cwd, "pi-work");
    assert_model(&f, PROFILE, &f.sandbox.0, "pi-work");

    let preview = preview_restore(&f);
    assert!(preview.contains(cwd.to_str().unwrap()), "{preview}");
    let sources = snapshot(&f.config);
    let project_before = snapshot(&cwd);
    success(&f.manage(RESTORE));
    let compiled = overlay(&f, PROFILE, &cwd);
    let id = project_id(&cwd);
    let spec = read_json(&f.data.join(SPEC));
    assert_eq!(spec["projects"][id]["receipt"], file_receipt(&compiled));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    assert_model(&f, PROFILE, &f.sandbox.0, "pi-work");
    assert_model(&f, OTHER, &cwd, "pi-work");
    for (path, before) in other {
        assert_eq!(snapshot(&path), before, "{path:?}");
    }
    assert_eq!(snapshot(&f.config), sources);
    assert_eq!(snapshot(&cwd), project_before);
    refuse_restore(&f);
}

#[test]
fn restoring_first_project_registration_removes_its_overlay() {
    let f = fixture();
    let cwd = f.sandbox.join("newly registered");
    provision_project(&f, &cwd);
    success(&f.manage(&["apply", PROFILE]));
    success(&project(&f, &["apply", PROFILE], &cwd));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    success(&f.manage(RESTORE));
    absent(&overlay(&f, PROFILE, &cwd));
    assert_model(&f, PROFILE, &cwd, "pi-work");
    refuse_restore(&f);
}

#[test]
fn only_successful_unregistration_revokes_the_snapshot_with_that_project() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));

    let missing = f.sandbox.join("unregistered checkout");
    fs::create_dir(&missing).unwrap();
    let before = snapshot(&f.sandbox.0);
    success(&project(&f, &["clean", PROFILE, "--dry-run"], &cwd));
    success(&project(&f, &["clean", PROFILE], &missing));
    assert_eq!(snapshot(&f.sandbox.0), before);
    recovery(&f, "available");

    let compiled = overlay(&f, PROFILE, &cwd);
    let saved = f.sandbox.join("verified overlay");
    fs::rename(&compiled, &saved).unwrap();
    fs::copy(&saved, &compiled).unwrap();
    let before = snapshot(&f.sandbox.0);
    failure(&project(&f, &["clean", PROFILE], &cwd));
    assert_eq!(snapshot(&f.sandbox.0), before);
    refuse_restore(&f);
    fs::remove_file(&compiled).unwrap();
    fs::rename(saved, &compiled).unwrap();
    recovery(&f, "available");

    let backup = backup(&f);
    let mut stored = snapshot(&backup);
    stored.remove(Path::new(""));
    assert!(stored.values().any(|entry| !entry.contents.is_empty()));
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&compiled);
    let remaining = snapshot(&backup);
    for (path, entry) in &stored {
        assert_eq!(remaining.get(path), Some(entry), "{path:?}");
    }
    recovery(&f, "none");
    refuse_restore(&f);
    assert_model(&f, PROFILE, &cwd, "pi-work");
}

#[test]
fn a_byte_identical_snapshot_replacement_cannot_authorize_restore() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    preview_restore(&f);

    let backup = backup(&f);
    let originals = f.sandbox.join("verified backups");
    fs::create_dir(&originals).unwrap();
    let mut count = 0;
    for file in fs::read_dir(&backup).unwrap() {
        let file = file.unwrap();
        if file.file_type().unwrap().is_file() {
            let path = file.path();
            let saved = originals.join(file.file_name());
            fs::rename(&path, &saved).unwrap();
            fs::copy(&saved, &path).unwrap();
            assert_ne!(file_receipt(&path), file_receipt(&saved));
            count += 1;
        }
    }
    assert!(count > 0);
    recovery(&f, "unknown");
    refuse_restore(&f);
    assert_model(&f, PROFILE, &cwd, "pi-work");

    for file in fs::read_dir(&originals).unwrap() {
        let file = file.unwrap();
        fs::rename(file.path(), backup.join(file.file_name())).unwrap();
    }
    success(&f.manage(RESTORE));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
}

#[test]
fn partial_full_clean_revokes_restore_before_deleting_and_can_be_retried() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let root = native_state(&f.data);
    let native_before = snapshot(&root);
    let compiled = overlay(&f, PROFILE, &cwd);
    let saved = f.sandbox.join("verified overlay");
    fs::rename(&compiled, &saved).unwrap();
    write(&compiled, "user overlay replacement\n");
    let before = snapshot(&f.sandbox.0);
    failure(&f.manage(&["clean", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&f.sandbox.0), before);

    for _ in 0..2 {
        failure(&f.manage(&["clean", PROFILE]));
        absent(&f.entry());
        assert_eq!(
            fs::read_to_string(&compiled).unwrap(),
            "user overlay replacement\n"
        );
        recovery(&f, "cleaning");
        refuse_restore(&f);
        assert_eq!(snapshot(&root), native_before);
    }
    let replacement = f.sandbox.join("saved user overlay");
    fs::rename(&compiled, &replacement).unwrap();
    fs::rename(saved, &compiled).unwrap();
    success(&f.manage(&["clean", PROFILE]));
    absent(&compiled);
    absent(&f.entry());
    recovery(&f, "none");
    refuse_restore(&f);
    assert_eq!(snapshot(&root), native_before);
    assert_eq!(
        fs::read_to_string(replacement).unwrap(),
        "user overlay replacement\n"
    );
}

#[test]
fn full_clean_with_no_matching_outputs_leaves_the_restore_target_available() {
    let f = fixture();
    let cwd = f.sandbox.join("unregistered checkout");
    provision_project(&f, &cwd);
    success(&f.manage(&["apply", PROFILE]));
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'fast'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    recovery(&f, "available");

    let originals = [
        (f.entry(), f.sandbox.join("original launcher")),
        (f.bin.join(LOCATOR), f.sandbox.join("original locator")),
        (f.data.join(SPEC), f.sandbox.join("original spec")),
    ];
    for (path, saved) in &originals {
        fs::rename(path, saved).unwrap();
        if saved.is_symlink() {
            symlink(fs::read_link(saved).unwrap(), path).unwrap();
        } else {
            fs::copy(saved, path).unwrap();
        }
        assert_ne!(file_receipt(path), file_receipt(saved), "{path:?}");
    }
    let before = snapshot(&f.sandbox.0);
    for args in [&["clean", PROFILE, "--dry-run"][..], &["clean", PROFILE]] {
        let output = f.manage(args);
        failure(&output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            snapshot(&f.sandbox.0) == before,
            "clean modified the Profile: {output:?}"
        );
    }
    for (path, saved) in originals {
        fs::rename(saved, path).unwrap();
    }
    recovery(&f, "available");
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_model(&f, PROFILE, &cwd, "pi-work");
    refuse_restore(&f);
}

#[test]
fn restore_rechecks_replaced_outputs_after_waiting_for_the_profile_lock() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    preview_restore(&f);

    let owner_dir = f.data.join(OWNER).parent().unwrap().to_owned();
    let guard = fs::File::open(&owner_dir).unwrap();
    guard.lock_shared().unwrap();
    let mut job = Job::start(&mut management(&f, RESTORE));
    job.wait_for_lock(&owner_dir, Some("WRITE"));
    let compiled = overlay(&f, PROFILE, &cwd);
    let saved = f.sandbox.join("verified overlay");
    fs::rename(&compiled, &saved).unwrap();
    fs::copy(&saved, &compiled).unwrap();
    assert_ne!(file_receipt(&saved), file_receipt(&compiled));
    let before = snapshot(&f.sandbox.0);
    drop(guard);
    let output = job.finish();
    failure(&output);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(snapshot(&f.sandbox.0), before, "{output:?}");

    fs::remove_file(&compiled).unwrap();
    fs::rename(saved, &compiled).unwrap();
    success(&f.manage(RESTORE));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
}

#[test]
fn a_waiting_launch_observes_a_coherent_generation_across_apply_restore_and_clean() {
    let f = fixture();
    let cwd = f.sandbox.join("project");
    provision_project(&f, &cwd);
    let revision = |model| {
        append(
            &f.config.join("config.local.toml"),
            &format!("[env]\nEDITOR = '{model}'\n"),
        );
        write(
            &f.config.join(PROFILE_TOML),
            format!("host = 'pi'\n[settings]\nmodel = '{model}'\n"),
        );
    };
    revision("work");
    success(&f.manage(&["apply", PROFILE]));
    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    revision("fast");

    let owner_dir = f.data.join(OWNER).parent().unwrap().to_owned();
    for (args, old, new) in [
        (&["apply", PROFILE][..], "work", Some("fast")),
        (RESTORE, "fast", Some("work")),
        (&["clean", PROFILE][..], "work", None),
    ] {
        let guard = fs::File::open(&owner_dir).unwrap();
        guard.lock().unwrap();
        let mut launching = Job::start(&mut launch(&f, PROFILE, &f.sandbox.0));
        launching.wait_for_lock(&owner_dir, Some("READ"));
        let mut writing = Job::start(&mut management(&f, args));
        // Writers may have a shared preflight. Both contenders must first queue.
        writing.wait_for_lock(&owner_dir, None);
        drop(guard);
        success(&writing.finish());

        let output = launching.finish();
        if output.status.success() {
            let observed = fields(&output);
            let model = observed
                .windows(2)
                .find_map(|pair| (pair[0] == "--model").then_some(pair[1]))
                .and_then(|id| id.strip_prefix("pi-"))
                .unwrap();
            assert!(model == old || Some(model) == new, "{output:?}");
            assert!(
                observed.contains(&format!("EDITOR={model}").as_str()),
                "{output:?}"
            );
        } else {
            assert!(new.is_none(), "{output:?}");
            failure(&output);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
        }
        if let Some(model) = new {
            assert_model(&f, PROFILE, &f.sandbox.0, &format!("pi-{model}"));
        } else {
            absent(&f.entry());
        }
    }
}

#[test]
fn restore_accepts_explicit_original_data_when_local_paths_are_unreadable() {
    let f = fixture();
    let cwd = f.sandbox.join("registered checkout");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    write(
        &cwd.join(".pryce.toml"),
        "[profiles.pi-work]\nmodel = 'work'\n",
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    f.configured("invalid = [\n");
    let sources = snapshot(&f.config);
    let restore = |args| run(management(&f, args).env("PRYCE_DATA_DIR", &f.data));
    let before = snapshot(&f.sandbox.0);
    success(&restore(RESTORE_PREVIEW));
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&restore(RESTORE));
    assert_model(&f, PROFILE, &cwd, "pi-fast");
    assert_eq!(snapshot(&f.config), sources);
}

#[test]
fn large_registered_project_unregistration_has_matching_preview_and_execution() {
    let f = fixture();
    let cwd = f.sandbox.join("large project");
    provision_project(&f, &cwd);
    let value = "x".repeat(70 * 1024);
    append(
        &f.config.join("config.local.toml"),
        &format!("[env]\nEDITOR = '{value}'\nPAGER = '{value}'\n"),
    );
    success(&project(&f, &["apply", PROFILE], &cwd));
    let compiled = overlay(&f, PROFILE, &cwd);
    assert!(compiled.is_file());

    let root = native_state(&f.data);
    let native = snapshot(&root);
    let before = snapshot(&f.sandbox.0);
    success(&project(&f, &["clean", PROFILE, "--dry-run"], &cwd));
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&compiled);
    assert_model(&f, PROFILE, &cwd, "pi-work");
    assert_eq!(snapshot(&root), native);
}

#[test]
fn restore_checks_the_size_of_the_merged_native_file_before_writing() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
    success(&f.manage(&["apply", PROFILE]));
    let models = f.data.join(ROOT).join("models.json");
    let mut large = read_json(&models);
    large["userSetting"] = json!("x".repeat(256 * 1024 - 100));
    write_json(&models, &large);
    assert!(fs::metadata(&models).unwrap().len() < 256 * 1024);

    for args in [RESTORE_PREVIEW, RESTORE] {
        let diagnostic = assert_rejected(&f, management(&f, args));
        assert!(diagnostic.contains("256 KiB"), "{diagnostic}");
    }
}

#[test]
fn same_provider_native_to_explicit_switch_is_rejected_before_delivery() {
    let f = fixture();
    let native = NATIVE_ACCOUNT.replace("native-office", "office-gateway");
    write(&f.config.join("config.toml"), model_catalog(&["work"]));
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    f.configured(&format!("{LOCAL_TOML}{native}"));
    success(&f.manage(&["apply", PROFILE]));
    let root = native_state(&f.data);
    let models = root.join("models.json");
    absent(&models);
    let assert_provider = |provider| {
        let cwd = &f.sandbox.0;
        assert_selection(
            &run(&mut launch(&f, PROFILE, cwd)),
            &f,
            PROFILE,
            cwd,
            provider,
            "pi-work",
            &[],
        );
    };
    assert_provider("office-gateway");

    f.configured(&format!("{LOCAL_TOML}{EXPLICIT_ACCOUNTS}"));
    private_store(&f, OFFICE_KEY);
    for args in [&["apply", PROFILE, "--dry-run"][..], &["apply", PROFILE]] {
        let diagnostic = assert_rejected(&f, management(&f, args));
        assert!(diagnostic.contains("office-gateway"), "{diagnostic}");
        assert!(
            diagnostic.contains("ID")
                && ["new", "different", "unused", "distinct"]
                    .iter()
                    .any(|word| diagnostic.contains(word)),
            "{diagnostic}"
        );
        absent(&models);
        assert_provider("office-gateway");
    }

    let distinct = EXPLICIT_ACCOUNTS.replace("office-gateway", "office-new");
    f.configured(&format!("{LOCAL_TOML}{distinct}"));
    success(&f.manage(&["apply", PROFILE, "--dry-run"]));
    success(&f.manage(&["apply", PROFILE]));
    assert_eq!(
        read_json(&models)["providers"]["office-new"]["baseUrl"],
        "https://office.example.invalid/v1"
    );
    assert_provider("office-new");
    success(&f.manage(RESTORE));
    assert_provider("office-gateway");
    if models.exists() {
        assert!(read_json(&models)["providers"].get("office-new").is_none());
    }
    refuse_restore(&f);
}

#[test]
fn json_show_and_apply_preview_agree_on_a_delivered_binding_after_restore() {
    const ORIGINAL: &str = "https://office.example.invalid/v1";
    const REBOUND: &str = "https://other-office.example.invalid/v1";

    let f = fixture();
    write(&f.config.join("config.toml"), model_catalog(&["work"]));
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    f.configured(&format!("{LOCAL_TOML}{NATIVE_ACCOUNT}"));
    success(&f.manage(&["apply", PROFILE]));
    let explicit = format!("{LOCAL_TOML}{EXPLICIT_ACCOUNTS}");
    f.configured(&explicit);
    private_store(&f, OFFICE_KEY);
    success(&f.manage(&["apply", PROFILE]));
    let models = f.data.join(ROOT).join("models.json");
    assert_eq!(
        read_json(&models)["providers"]["office-gateway"]["baseUrl"],
        ORIGINAL
    );
    success(&f.manage(RESTORE));
    assert_model(&f, PROFILE, &f.sandbox.0, "pi-work");

    let inspect = |status| {
        let before = snapshot(&f.sandbox.0);
        let show = f.manage(&["show", PROFILE, "--json"]);
        let preview = f.manage(&["apply", PROFILE, "--dry-run", "--json"]);
        assert_eq!(snapshot(&f.sandbox.0), before);
        [(&preview, "apply", true), (&show, "show", false)].map(|(output, command, dry_run)| {
            no_credentials(&output.stdout);
            let report = json_report(output, command, status, dry_run);
            let stdout = std::str::from_utf8(&output.stdout).unwrap();
            for endpoint in [ORIGINAL, REBOUND] {
                assert!(!stdout.contains(endpoint), "{report}");
            }
            report
        })
    };
    for report in inspect(0) {
        assert!(
            report["issues"]
                .as_array()
                .unwrap()
                .iter()
                .all(|issue| issue["code"] != "native_conflict"),
            "{report}"
        );
    }

    f.configured(&explicit.replace(ORIGINAL, REBOUND));
    for report in inspect(1) {
        let issue = report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "native_conflict" && issue["profile"] == PROFILE)
            .unwrap_or_else(|| panic!("{report}"));
        assert_eq!(issue["severity"], "error", "{report}");
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("provider id")
                && ["new", "distinct", "different", "unused"]
                    .iter()
                    .any(|word| remedy.contains(word)),
            "{report}"
        );
    }

    f.configured(&explicit);
    success(&f.manage(&["apply", PROFILE]));
    assert_eq!(
        read_json(&models)["providers"]["office-gateway"]["baseUrl"],
        ORIGINAL
    );
}

#[path = "m1_5_recovery/followup.rs"]
mod followup;

#[path = "m1_5_recovery/diagnostics.rs"]
mod recovery_diagnostics;
