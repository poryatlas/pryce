use super::*;

const REBOUND_LAB: &str = "https://rebound.example.invalid/v1";

fn stage_path(path: &Path, owner: &Value, kind: &str) -> PathBuf {
    let token = owner["publication"].as_str().unwrap();
    path.with_file_name(format!(".pryce-{token}-{kind}"))
}

fn rewind(path: &Path, saved: &Path, stage: &Path) {
    fs::rename(path, stage).unwrap();
    fs::rename(saved, path).unwrap();
}

pub(super) fn interrupted_owner(f: &Fixture, prior: &Value) -> Value {
    let mut owner = v1_owner(f);
    owner["publication"] = json!("1-2");
    owner["state"] = json!("publishing");
    owner["prior_spec"] = json!([prior["expected"], prior["outputs"]["spec"]]);
    owner
}

fn apply_with_lab(f: &Fixture) -> Command {
    let mut command = management(f, &["apply", PROFILE]);
    command.env("LAB_API_KEY", LAB_KEY);
    command
}

fn rebind_lab(f: &Fixture) {
    let accounts = EXPLICIT_ACCOUNTS.replace("https://lab.example.invalid/v1", REBOUND_LAB);
    f.configured(&format!("{LOCAL_TOML}{accounts}"));
}

fn clean_interrupted(f: &Fixture, managed: &[PathBuf]) -> Output {
    let before = snapshot(&f.sandbox.0);
    let preview = f.manage(&["clean", PROFILE, "--dry-run"]);
    success(&preview);
    assert_eq!(snapshot(&f.sandbox.0), before);

    let root = f.data.join(ROOT);
    let native = snapshot(&root);
    success(&f.manage(&["clean", PROFILE]));
    assert_eq!(snapshot(&root), native);
    for path in [&f.entry(), &f.bin.join(LOCATOR), &f.data.join(SPEC)]
        .into_iter()
        .chain(managed)
    {
        absent(path);
    }
    preview
}

fn assert_project_preview(f: &Fixture, cwd: &Path, preview: Output) {
    let compiled = overlay(f, PROFILE, cwd);
    assert_eq!(
        std::str::from_utf8(&preview.stdout).unwrap(),
        format!(
            "Would clean matching registered outputs.\n\
             Launcher: {:?}\nLocator: {:?}\nLaunch spec: {:?}\n\
             Project root: {cwd:?}\nManaged overlay path: {compiled:?}\n",
            f.entry(),
            f.bin.join(LOCATOR),
            f.data.join(SPEC)
        )
    );
}

struct Interrupted {
    fixture: Fixture,
    project_root: PathBuf,
    models: PathBuf,
    staged_models: PathBuf,
    managed: [PathBuf; 3],
}

fn interrupted_update(native_renamed: bool) -> Interrupted {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    let cwd = f.sandbox.join("registered project");
    let source = cwd.join(".pryce.toml");
    write(&source, "[profiles.pi-work]\nmodel = 'fast'\n");
    success(&project(&f, &["apply", PROFILE], &cwd));
    let models = native_state(&f.data).join("models.json");
    let spec = f.data.join(SPEC);
    let compiled = overlay(&f, PROFILE, &cwd);
    let owner_path = f.data.join(OWNER);
    let prior = v1_owner(&f);

    let saved_models = f.sandbox.join("previous models");
    let saved_spec = f.sandbox.join("previous spec");
    let saved_overlay = f.sandbox.join("previous overlay");
    fs::hard_link(&models, &saved_models).unwrap();
    fs::hard_link(&spec, &saved_spec).unwrap();
    fs::hard_link(&compiled, &saved_overlay).unwrap();

    write(&source, "[profiles.pi-work]\nmodel = 'review'\n");
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'review'\nmodels = ['work', 'fast', 'review']\n",
    );
    success(&run(apply_with_lab(&f).arg("--project").arg(&cwd)));
    let mut owner = interrupted_owner(&f, &prior);
    owner["native_before"] = prior["expected"]["plan"].clone();
    owner["native_stage"] = file_receipt(&models);

    // At the receipt boundary, only the native file may have been renamed.
    let staged_models = stage_path(&models, &owner, "models.json");
    if !native_renamed {
        rewind(&models, &saved_models, &staged_models);
    }
    let staged_spec = stage_path(&spec, &owner, "launch-spec");
    let staged_overlay = stage_path(&compiled, &owner, "project-overlay");
    rewind(&spec, &saved_spec, &staged_spec);
    rewind(&compiled, &saved_overlay, &staged_overlay);
    write_json(&owner_path, &owner);

    Interrupted {
        fixture: f,
        project_root: cwd,
        models,
        staged_models,
        managed: [compiled, staged_spec, staged_overlay],
    }
}

#[test]
fn staged_native_update_keeps_old_plan_and_discards_only_the_matching_stage() {
    for edited in [false, true] {
        let p = interrupted_update(false);
        let f = &p.fixture;
        if edited {
            // An edit in place keeps the receipt inode but changes the bytes.
            write(&p.staged_models, "user edit to the staged file\n");
        }
        clean_interrupted(f, &p.managed);
        rebind_lab(f);

        let before = snapshot(&f.sandbox.0);
        success(&run(apply_with_lab(f).arg("--dry-run")));
        assert_eq!(snapshot(&f.sandbox.0), before);
        success(&run(&mut apply_with_lab(f)));
        assert_eq!(
            read_json(&p.models)["providers"]["lab-gateway"]["baseUrl"],
            REBOUND_LAB
        );
        if edited {
            assert_eq!(
                fs::read_to_string(&p.staged_models).unwrap(),
                "user edit to the staged file\n"
            );
        } else {
            absent(&p.staged_models);
        }
    }
}

#[test]
fn renamed_native_update_retains_provider_binding_and_repairs_a_missing_row() {
    let p = interrupted_update(true);
    let f = &p.fixture;
    let delivered = read_json(&p.models);
    let preview = clean_interrupted(f, &p.managed);
    assert_project_preview(f, &p.project_root, preview);

    rebind_lab(f);
    let error = assert_rejected(f, apply_with_lab(f));
    assert!(error.contains("belongs to another binding"), "{error}");

    f.configured(&format!("{LOCAL_TOML}{EXPLICIT_ACCOUNTS}"));
    let mut missing = delivered.clone();
    missing["providers"]
        .as_object_mut()
        .unwrap()
        .remove("lab-gateway");
    write_json(&p.models, &missing);
    success(&run(&mut apply_with_lab(f)));
    assert_eq!(read_json(&p.models), delivered);
    let cwd = &f.sandbox.0;
    let output = run(launch(f, PROFILE, cwd).env("LAB_API_KEY", LAB_KEY));
    assert_selection(&output, f, PROFILE, cwd, "lab-gateway", "pi-review", &[]);
}

#[test]
fn ambiguous_native_receipt_refuses_to_write() {
    for both_match in [false, true] {
        let p = interrupted_update(true);
        let f = &p.fixture;
        if both_match {
            fs::hard_link(&p.models, &p.staged_models).unwrap();
        } else {
            let saved = f.sandbox.join("receipt inode");
            fs::rename(&p.models, &saved).unwrap();
            // Identical live bytes still cannot establish which inode was published.
            fs::copy(saved, &p.models).unwrap();
            write(&p.staged_models, "user replacement\n");
        }
        clean_interrupted(f, &p.managed);
        let error = assert_rejected(f, apply_with_lab(f));
        assert!(
            error.contains("cannot establish which managed Pi rows"),
            "{error}"
        );
    }
}

#[test]
fn v1_interrupted_same_provider_model_update_allows_republish_after_clean() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let models = native_state(&f.data).join("models.json");
    let spec = f.data.join(SPEC);
    let owner_path = f.data.join(OWNER);
    let prior = v1_owner(&f);

    let saved_models = f.sandbox.join("same-provider prev models");
    let saved_spec = f.sandbox.join("same-provider prev spec");
    fs::hard_link(&models, &saved_models).unwrap();
    fs::hard_link(&spec, &saved_spec).unwrap();

    // Update the SAME provider (office-gateway) to include both 'work' and 'fast'.
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\nmodels = ['work', 'fast']\n",
    );
    success(&f.manage(&["apply", PROFILE]));
    let mut owner = interrupted_owner(&f, &prior);
    owner["native_before"] = prior["expected"]["plan"].clone();
    owner["native_stage"] = file_receipt(&models);

    let staged_models = stage_path(&models, &owner, "models.json");
    let staged_spec = stage_path(&spec, &owner, "launch-spec");
    rewind(&models, &saved_models, &staged_models);
    rewind(&spec, &saved_spec, &staged_spec);
    write_json(&owner_path, &owner);

    clean_interrupted(&f, &[staged_spec]);
    let cleaned = read_json(&owner_path);
    assert_eq!(cleaned["state"], "idle");
    assert!(cleaned["native_before"].is_object());
    assert!(cleaned["native_stage"].is_object());

    // show, apply --dry-run and apply must all resolve the live old plan via native_plan().
    success(&f.manage(&["show", PROFILE, "--json"]));
    let before = snapshot(&f.sandbox.0);
    success(&f.manage(&["apply", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&f.manage(&["apply", PROFILE]));
    absent(&staged_models);
    let live = read_json(&models);
    assert_eq!(
        live["providers"]["office-gateway"]["models"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn clean_removes_the_overlay_indexed_only_by_the_prior_spec() {
    let f = fixture();
    let cwd = f.sandbox.join("unregistered project");
    provision_project(&f, &cwd);
    success(&project(&f, &["apply", PROFILE], &cwd));
    let spec = f.data.join(SPEC);
    let compiled = overlay(&f, PROFILE, &cwd);
    let owner_path = f.data.join(OWNER);
    let prior = v1_owner(&f);
    let saved_spec = f.sandbox.join("previous spec");
    let saved_overlay = f.sandbox.join("previous overlay");
    fs::hard_link(&spec, &saved_spec).unwrap();
    fs::hard_link(&compiled, &saved_overlay).unwrap();
    success(&project(&f, &["clean", PROFILE], &cwd));
    absent(&compiled);

    let owner = interrupted_owner(&f, &prior);
    let staged_spec = stage_path(&spec, &owner, "launch-spec");
    rewind(&spec, &saved_spec, &staged_spec);
    fs::rename(saved_overlay, &compiled).unwrap();
    write_json(&owner_path, &owner);

    let before = snapshot(&f.sandbox.0);
    let retries = [
        &["clean", PROFILE, "--dry-run"][..],
        &["clean", PROFILE][..],
    ];
    let results = retries.map(|args| {
        let output = project(&f, args, &cwd);
        assert!(snapshot(&f.sandbox.0) == before, "{args:?}: {output:?}");
        output
    });
    assert!(
        results.iter().all(|output| output.status.code() == Some(1)),
        "project clean preview and retry must both fail: {results:?}"
    );
    let data = format!("PRYCE_DATA_DIR={}", f.data.display());
    let pryce = fs::canonicalize(PRYCE).unwrap();
    for output in results {
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        assert!(stderr.contains("incomplete"), "{stderr}");
        let command = stderr
            .lines()
            .find_map(|line| line.find("PRYCE_DATA_DIR=").map(|start| &line[start..]))
            .unwrap_or_else(|| panic!("missing Profile clean command: {stderr}"));
        assert_eq!(
            literal_shell_words(command),
            [
                data.as_str(),
                pryce.to_str().unwrap(),
                "--config-dir",
                f.config.to_str().unwrap(),
                "clean",
                PROFILE,
            ],
            "{stderr}"
        );
    }

    let preview = clean_interrupted(&f, &[compiled, staged_spec]);
    assert_project_preview(&f, &cwd, preview);
}
