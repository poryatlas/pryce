use super::*;

const APPLY: &[&str] = &["apply", PROFILE];
const PROMPT: &str = "assets/prompts/recovery.md";
const CLEAN: &[&str] = &["clean", PROFILE];
const CLEAN_PREVIEW: &[&str] = &["clean", PROFILE, "--dry-run"];

fn report(f: &Fixture, args: &[&str], status: i32, dry_run: bool) -> Value {
    let mut json_args = args.to_vec();
    json_args.push("--json");
    if dry_run {
        json_args.push("--dry-run");
    }
    json_report(&f.manage(&json_args), args[0], status, dry_run)
}

fn owner(f: &Fixture) -> Value {
    read_json(&f.data.join(OWNER))
}

pub(super) fn asset_tokens(registration: &Value) -> Vec<String> {
    registration["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|generation| generation["token"].as_str().unwrap().to_owned())
        .collect()
}

fn asset_dir(f: &Fixture, token: &str) -> PathBuf {
    f.data.join("compiled/assets").join(PROFILE).join(token)
}

fn active_prompt(f: &Fixture) -> Option<PathBuf> {
    let output = run(&mut launch(f, PROFILE, &f.sandbox.0));
    let paths: Vec<_> = fields(&output)
        .windows(2)
        .filter(|pair| pair[0] == "--prompt-template")
        .map(|pair| PathBuf::from(pair[1]))
        .collect();
    assert!(paths.len() <= 1, "{paths:?}");
    paths.into_iter().next()
}

fn replace_output(path: &Path, original: &Path) {
    fs::rename(path, original).unwrap();
    if original.is_symlink() {
        symlink(fs::read_link(original).unwrap(), path).unwrap();
    } else {
        fs::copy(original, path).unwrap();
    }
    assert_ne!(file_receipt(path), file_receipt(original));
}

struct Published {
    f: Fixture,
    cwd: PathBuf,
    overlay: PathBuf,
    outputs: Vec<PathBuf>,
}

impl Published {
    fn new() -> Self {
        let f = fixture();
        configure_explicit(&f);
        private_store(&f, OFFICE_KEY);
        append(
            &f.config.join("config.toml"),
            "[common]\nprompts = ['recovery']\n",
        );
        write(&f.config.join(PROMPT), "first publication\n");
        let cwd = f.sandbox.join("registered checkout");
        write(
            &cwd.join(".pryce.toml"),
            "[profiles.pi-work]\nmodel = 'fast'\n",
        );
        success(&project(&f, APPLY, &cwd));
        success(&run(management(&f, APPLY)
            .arg("--project")
            .arg(&cwd)
            .env("LAB_API_KEY", LAB_KEY)));
        success(&f.manage(RESTORE));
        write(
            &f.config.join(PROFILE_TOML),
            "host = 'pi'\n[settings]\nmodel = 'work'\nmodels = ['work', 'fast']\n",
        );
        write(&f.config.join(PROMPT), "second publication\n");
        success(&project(&f, APPLY, &cwd));
        native_state(&f.data);
        let registration = owner(&f);
        assert_eq!(registration["state"], "published");
        assert!(registration["backup"].is_object(), "{registration}");
        assert!(
            registration["bindings"]["lab-gateway"].is_array(),
            "{registration}"
        );
        let tokens = asset_tokens(&registration);
        assert_eq!(tokens.len(), 2, "{registration}");
        let overlay = overlay(&f, PROFILE, &cwd);
        let mut outputs = vec![
            f.entry(),
            f.bin.join(LOCATOR),
            f.data.join(SPEC),
            overlay.clone(),
        ];
        outputs.extend(tokens.iter().map(|token| asset_dir(&f, token).join(PROMPT)));
        Self {
            f,
            cwd,
            overlay,
            outputs,
        }
    }

    fn remove_outputs(&self) {
        for path in &self.outputs {
            fs::remove_file(path).unwrap();
            absent(path);
        }
    }
}

#[test]
fn followup_clean_absent_outputs_previews_revocation_project_and_native_preservation() {
    let published = Published::new();
    published.remove_outputs();
    let f = &published.f;
    let before = snapshot(&f.sandbox.0);
    let text = f.manage(CLEAN_PREVIEW);
    success(&text);
    let text = String::from_utf8(text.stdout).unwrap();
    let json = report(f, CLEAN, 0, true);
    assert_eq!(snapshot(&f.sandbox.0), before);

    let result = &json["profiles"][0];
    assert_eq!(
        (&result["recovery"], &result["project_paths"]),
        (&json!("would_revoke"), &json!([published.overlay])),
        "{json}\n{text}"
    );
    let lower = text.to_ascii_lowercase();
    assert!(
        ["restore", "recovery"]
            .iter()
            .any(|word| lower.contains(word))
            && ["revoke", "invalidat", "eligib", "no longer", "disable"]
                .iter()
                .any(|word| lower.contains(word)),
        "{text}"
    );
    assert!(
        [
            "unregister",
            "deregister",
            "un-register",
            "remove registration"
        ]
        .iter()
        .any(|word| lower.contains(word))
            && text.contains(published.overlay.to_str().unwrap()),
        "{text}"
    );
    assert!(
        [
            "preserv",
            "retain",
            "keep",
            "left intact",
            "untouched",
            "unchanged"
        ]
        .iter()
        .any(|word| lower.contains(word))
            && ["native", "roots"].iter().any(|word| lower.contains(word)),
        "{text}"
    );
}

#[test]
fn followup_clean_absent_outputs_goes_idle_and_allows_reapply() {
    let published = Published::new();
    published.remove_outputs();
    let f = &published.f;
    let previous = owner(f);
    let root = f.data.join(ROOT);
    let native = snapshot(&root);
    let history = snapshot(&backup(f));
    let result = report(f, CLEAN, 0, false);
    let cleaned = owner(f);
    let native_after = snapshot(&root);
    let history_after = snapshot(&backup(f));
    let reapplied = f.manage(APPLY);
    assert_eq!(
        (&result["profiles"][0]["cleanup"], &cleaned["state"]),
        (&json!("cleaned"), &json!("idle")),
        "{result}\n{reapplied:?}"
    );
    assert!(cleaned["backup"].is_null(), "{cleaned}");
    assert!(cleaned["expected"]["projects"].is_null(), "{cleaned}");
    for field in ["profile", "host", "config_dir", "root_id", "bindings"] {
        assert_eq!(cleaned[field], previous[field], "{field}");
    }
    assert_eq!(native_after, native);
    assert_eq!(history_after, history);
    success(&reapplied);
    absent(&published.overlay);
    assert!(read_json(&f.data.join(SPEC))["projects"].is_null());
    let prompt = active_prompt(f).unwrap();
    let args = [
        "--no-prompt-templates",
        "--prompt-template",
        prompt.to_str().unwrap(),
    ];
    assert_selection(
        &run(&mut launch(f, PROFILE, &published.cwd)),
        f,
        PROFILE,
        &published.cwd,
        "office-gateway",
        "pi-work",
        &args,
    );
    refuse_restore(f);
    success(&project(f, APPLY, &published.cwd));
    assert_selection(
        &run(&mut launch(f, PROFILE, &published.cwd)),
        f,
        PROFILE,
        &published.cwd,
        "office-gateway",
        "pi-fast",
        &args,
    );
}

fn assert_clean_rejected(f: &Fixture) {
    let before = snapshot(&f.sandbox.0);
    for (args, dry_run) in [(CLEAN_PREVIEW, true), (CLEAN, false)] {
        let output = f.manage(args);
        failure(&output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(snapshot(&f.sandbox.0), before, "{args:?}");
        report(f, CLEAN, 1, dry_run);
        assert_eq!(snapshot(&f.sandbox.0), before, "{args:?}");
    }
}

#[test]
fn followup_clean_refuses_all_replaced_or_unverifiable_outputs_without_writes() {
    let published = Published::new();
    let f = &published.f;
    let originals: Vec<_> = published
        .outputs
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let original = f.sandbox.join(&format!("original output {index}"));
            replace_output(path, &original);
            original
        })
        .collect();
    assert_clean_rejected(f);

    published.remove_outputs();
    let bin = f.sandbox.join("empty launcher directory");
    fs::rename(&f.bin, &bin).unwrap();
    symlink(&bin, &f.bin).unwrap();
    assert_clean_rejected(f);
    fs::remove_file(&f.bin).unwrap();
    fs::rename(bin, &f.bin).unwrap();
    for (original, path) in originals.iter().zip(&published.outputs) {
        fs::rename(original, path).unwrap();
    }
    success(&f.manage(RESTORE_PREVIEW));
}

#[test]
fn followup_clean_absent_outputs_refuses_a_replaced_native_root() {
    let published = Published::new();
    published.remove_outputs();
    let f = &published.f;
    let root = f.data.join(ROOT);
    let saved = f.sandbox.join("original native root");
    fs::rename(&root, &saved).unwrap();
    native_state(&f.data);
    assert_ne!(file_receipt(&root), file_receipt(&saved));
    assert_clean_rejected(f);
}

pub(super) struct PendingAssets {
    pub(super) f: Fixture,
    pub(super) cwd: PathBuf,
    pub(super) tokens: Vec<String>,
    paths: [PathBuf; 3],
    original: PathBuf,
    first: Output,
}

impl PendingAssets {
    pub(super) fn new(register: bool) -> Self {
        let f = fixture();
        let cwd = f.sandbox.join("registered checkout");
        fs::create_dir(&cwd).unwrap();
        write(
            &f.config.join("config.toml"),
            "[common]\nprompts = ['recovery']\n",
        );
        let publish = || {
            let args = ["apply", PROFILE, "--json"];
            if register {
                project(&f, &args, &cwd)
            } else {
                f.manage(&args)
            }
        };
        write(&f.config.join(PROMPT), "generation one\n");
        json_report(&publish(), "apply", 0, false);
        let g1 = active_prompt(&f).unwrap();
        write(&f.config.join(PROMPT), "generation two\n");
        json_report(&publish(), "apply", 0, false);
        let g2 = active_prompt(&f).unwrap();
        let original = f.sandbox.join("original expired prompt");
        replace_output(&g1, &original);
        write(&f.config.join(PROMPT), "generation three\n");
        let first = publish();
        json_report(&first, "apply", 1, false);
        let g3 = active_prompt(&f).unwrap();
        assert_eq!(fs::read_to_string(&g3).unwrap(), "generation three\n");
        let tokens = asset_tokens(&owner(&f));
        let paths = [g1, g2, g3];
        assert_eq!(
            tokens
                .iter()
                .map(|token| asset_dir(&f, token).join(PROMPT))
                .collect::<Vec<_>>(),
            paths
        );
        Self {
            f,
            cwd,
            tokens,
            paths,
            original,
            first,
        }
    }

    pub(super) fn clear_conflict(&self) -> PathBuf {
        let user_copy = self.f.sandbox.join("saved user replacement");
        fs::rename(&self.paths[0], &user_copy).unwrap();
        fs::rename(&self.original, &self.paths[0]).unwrap();
        user_copy
    }

    pub(super) fn update_env(&self) {
        append(
            &self.f.config.join("config.local.toml"),
            "[env]\nEDITOR = 'updated-editor'\n",
        );
    }

    pub(super) fn assert_g3_active(&self) {
        assert_eq!(active_prompt(&self.f), Some(self.paths[2].clone()));
    }
}

fn cleanup_fields(document: &Value) -> (&str, &str, Vec<&str>) {
    let result = &document["profiles"][0];
    let codes = document["issues"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|issue| issue["severity"] == "error")
        .map(|issue| issue["code"].as_str().unwrap())
        .collect();
    (
        result["publication"].as_str().unwrap(),
        result["cleanup"].as_str().unwrap(),
        codes,
    )
}

#[test]
fn followup_expired_asset_conflict_reports_active_publication_in_json() {
    let state = PendingAssets::new(false);
    let f = &state.f;
    let first = json_report(&state.first, "apply", 1, false);
    let before = snapshot(&f.sandbox.0);
    let preview = report(f, APPLY, 1, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let retry = report(f, APPLY, 1, false);
    assert_eq!(snapshot(&f.sandbox.0), before);
    state.assert_g3_active();

    assert_eq!(
        [
            cleanup_fields(&first),
            cleanup_fields(&preview),
            cleanup_fields(&retry)
        ],
        [
            ("updated", "pending", vec!["cleanup_failed"]),
            ("current", "pending", vec!["cleanup_failed"]),
            ("current", "pending", vec!["cleanup_failed"]),
        ],
        "first: {first}\npreview: {preview}\nretry: {retry}"
    );
    for document in [&first, &preview, &retry] {
        let issue = document["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "cleanup_failed")
            .unwrap();
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("conflict")
                && remedy.contains("retry")
                && ["move", "rename"].iter().any(|word| remedy.contains(word)),
            "{document}"
        );
    }
}

#[test]
fn followup_env_update_snapshot_drops_pruned_asset_generation() {
    let state = PendingAssets::new(false);
    let f = &state.f;
    let replacement = state.clear_conflict();
    let replacement_before = snapshot(&replacement);
    state.update_env();
    let before = snapshot(&f.sandbox.0);
    let preview = report(f, APPLY, 0, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(
        preview["profiles"][0]["publication"], "would_publish",
        "{preview}"
    );
    let applied = report(f, APPLY, 0, false);
    assert_eq!(
        applied["profiles"][0]["publication"], "updated",
        "{applied}"
    );
    let registration = owner(f);
    let token = registration["backup"]["token"].as_str().unwrap();
    let predecessor = read_json(&backup(f).join(format!("{token}.json")));
    absent(&state.paths[0]);
    assert_eq!(snapshot(&replacement), replacement_before);
    state.assert_g3_active();
    let output = run(&mut launch(f, PROFILE, &f.sandbox.0));
    assert!(
        fields(&output).contains(&"EDITOR=updated-editor"),
        "{output:?}"
    );
    assert_eq!(asset_tokens(&registration), state.tokens[1..]);
    assert_eq!(asset_tokens(&predecessor["owner"]), state.tokens[1..]);
}

#[test]
fn followup_restore_from_pending_cleanup_reuses_previous_generation_and_reports_dirs() {
    let state = PendingAssets::new(false);
    let f = &state.f;
    let replacement = state.clear_conflict();
    let saved = snapshot(&replacement);
    let g2_receipt = file_receipt(&state.paths[1]);
    let before = snapshot(&f.sandbox.0);
    let text = preview_restore(f);
    let preview = report(f, RESTORE, 0, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let applied = report(f, RESTORE, 0, false);
    assert_eq!(active_prompt(f), Some(state.paths[1].clone()));
    assert_eq!(file_receipt(&state.paths[1]), g2_receipt);
    assert_eq!(
        fs::read_to_string(&state.paths[1]).unwrap(),
        "generation two\n"
    );
    absent(&state.paths[0]);
    assert_eq!(snapshot(&replacement), saved);
    refuse_restore(f);
    let expected = asset_dir(f, &state.tokens[1]);
    let former = asset_dir(f, &state.tokens[2]);
    let expired = asset_dir(f, &state.tokens[0]);
    for document in [&preview, &applied] {
        let result = &document["profiles"][0];
        let paths = result["asset_paths"]
            .as_array()
            .unwrap_or_else(|| panic!("{document}"));
        assert!(paths.contains(&json!(expected)), "{document}");
        assert!(
            paths
                .iter()
                .all(|path| path == &json!(expected) || path == &json!(former)),
            "{document}"
        );
        assert!(result["models_path"].is_null(), "{document}");
    }
    assert_eq!(
        preview["profiles"][0]["asset_paths"],
        applied["profiles"][0]["asset_paths"]
    );
    assert!(text.contains(expected.to_str().unwrap()), "{text}");
    assert!(!text.contains(expired.to_str().unwrap()), "{text}");
    assert!(!text.contains("models.json"), "{text}");
}

#[test]
fn followup_restore_rebuilds_missing_previous_assets() {
    let state = PendingAssets::new(false);
    let f = &state.f;
    let replacement = state.clear_conflict();
    let saved = snapshot(&replacement);
    fs::remove_file(&state.paths[1]).unwrap();
    preview_restore(f);
    success(&f.manage(RESTORE));
    let rebuilt = active_prompt(f).unwrap();
    assert!(!state.paths.contains(&rebuilt), "{rebuilt:?}");
    assert_eq!(fs::read_to_string(rebuilt).unwrap(), "generation two\n");
    absent(&state.paths[0]);
    absent(&state.paths[1]);
    assert_eq!(snapshot(&replacement), saved);
    refuse_restore(f);
}

#[test]
fn followup_restore_to_an_empty_generation_keeps_already_delivered_assets() {
    let f = fixture();
    success(&f.manage(APPLY));
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['recovery']\n",
    );
    write(&f.config.join(PROMPT), "delivered to the old launcher\n");
    success(&f.manage(APPLY));
    let path = active_prompt(&f).unwrap();
    let delivered = snapshot(&path);
    preview_restore(&f);
    success(&f.manage(RESTORE));
    assert_eq!(active_prompt(&f), None);
    assert_eq!(snapshot(&path), delivered);
    let record = owner(&f);
    let generations = record["assets"].as_array().unwrap();
    assert_eq!(generations.len(), 2, "{record}");
    assert_eq!(generations.last().unwrap()["files"], json!({}));
    refuse_restore(&f);
}

#[test]
fn followup_proxy_only_restore_does_not_report_models_file() {
    for json_mode in [true, false] {
        let f = fixture();
        success(&f.manage(APPLY));
        write(
            &f.config.join(PROFILE_TOML),
            "host = 'pi'\n[settings]\nproxy = 'off'\n",
        );
        success(&f.manage(APPLY));
        let inherited = "http://fixture.invalid:9876";
        let launch_with_proxy =
            || run(launch(&f, PROFILE, &f.sandbox.0).env("HTTP_PROXY", inherited));
        assert!(fields(&launch_with_proxy()).contains(&"HTTP_PROXY=unset"));
        let root = f.data.join(ROOT);
        let native = snapshot(&root);
        let whole = snapshot(&f.sandbox.0);
        let args = if json_mode {
            &["apply", PROFILE, "--restore", "--json"][..]
        } else {
            RESTORE
        };
        let mut preview_args = args.to_vec();
        preview_args.push("--dry-run");
        let preview = f.manage(&preview_args);
        assert_eq!(snapshot(&f.sandbox.0), whole);
        let applied = f.manage(args);
        assert!(fields(&launch_with_proxy()).contains(&format!("HTTP_PROXY={inherited}").as_str()));
        assert_eq!(snapshot(&root), native);
        for (output, dry_run) in [(&preview, true), (&applied, false)] {
            if json_mode {
                let document = json_report(output, "apply", 0, dry_run);
                assert!(
                    document["profiles"][0]["models_path"].is_null(),
                    "{document}"
                );
            } else {
                success(output);
                let text = String::from_utf8_lossy(&output.stdout);
                assert!(!text.contains("models.json"), "{text}");
            }
        }
    }
}

#[test]
fn followup_restore_reports_native_file_when_only_managed_row_presence_changes() {
    let f = fixture();
    configure_explicit(&f);
    private_store(&f, OFFICE_KEY);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\n[settings]\nmodel = 'work'\n",
    );
    success(&f.manage(APPLY));
    let cwd = f.sandbox.join("registered checkout");
    fs::create_dir(&cwd).unwrap();
    success(&project(&f, APPLY, &cwd));
    let models = f.data.join(ROOT).join("models.json");
    let mut edited = read_json(&models);
    let providers = edited["providers"].as_object_mut().unwrap();
    let row = providers.remove("office-gateway").unwrap();
    providers.insert(
        "user-provider".into(),
        json!({"models": [{"id": "keep-me"}]}),
    );
    write_json(&models, &edited);

    let before = snapshot(&f.sandbox.0);
    let text = preview_restore(&f);
    let preview = report(&f, RESTORE, 0, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let applied = report(&f, RESTORE, 0, false);
    edited["providers"]["office-gateway"] = row;
    assert_eq!(read_json(&models), edited);
    absent(&overlay(&f, PROFILE, &cwd));
    assert_eq!(
        [
            &preview["profiles"][0]["models_path"],
            &applied["profiles"][0]["models_path"]
        ],
        [&json!(models), &json!(models)],
        "{preview}\n{applied}\n{text}"
    );
    assert!(text.contains(models.to_str().unwrap()), "{text}");
}

#[test]
fn show_reports_pending_expired_asset_and_replaced_backup_asset_conflicts() {
    let state = PendingAssets::new(false);
    let f = &state.f;
    let before = snapshot(&f.sandbox.0);
    let show_blocked = report(f, &["show", PROFILE], 1, false);
    let restore_blocked = report(f, RESTORE, 1, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(
        show_blocked["profiles"][0]["cleanup"], "pending",
        "{show_blocked}"
    );
    assert_eq!(
        show_blocked["profiles"][0]["recovery"], "unknown",
        "{show_blocked}"
    );
    for doc in [&show_blocked, &restore_blocked] {
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "cleanup_failed")
            .unwrap_or_else(|| panic!("missing cleanup_failed: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("move")
                && remedy.contains("retry")
                && !remedy.contains("same operation"),
            "{doc}"
        );
    }

    let _saved = state.clear_conflict();
    let show_ready = report(f, &["show", PROFILE], 0, false);
    let restore_ready = report(f, RESTORE, 0, true);
    assert_eq!(
        show_ready["profiles"][0]["cleanup"], "pending",
        "{show_ready}"
    );
    assert_eq!(
        show_ready["profiles"][0]["recovery"], "available",
        "{show_ready}"
    );
    assert_eq!(
        show_ready["profiles"][0]["applied"], "current",
        "{show_ready}"
    );
    assert_eq!(
        restore_ready["profiles"][0]["recovery"], "available",
        "{restore_ready}"
    );

    let f = fixture();
    write(
        &f.config.join("config.toml"),
        "[common]\nprompts = ['recovery']\n",
    );
    write(&f.config.join(PROMPT), "generation one\n");
    success(&f.manage(APPLY));
    let g1 = active_prompt(&f).unwrap();
    write(&f.config.join(PROMPT), "generation two\n");
    success(&f.manage(APPLY));
    let original = f.sandbox.join("original backup prompt");
    replace_output(&g1, &original);

    let before = snapshot(&f.sandbox.0);
    let show_replaced = report(&f, &["show", PROFILE], 1, false);
    let restore_replaced = report(&f, RESTORE, 1, true);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert_eq!(
        show_replaced["profiles"][0]["recovery"], "unknown",
        "{show_replaced}"
    );
    for doc in [&show_replaced, &restore_replaced] {
        let issue = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "publication_invalid")
            .unwrap_or_else(|| panic!("missing publication_invalid: {doc}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("preserve") && remedy.contains("restore"),
            "{doc}"
        );
    }
}

#[test]
fn full_clean_with_retired_snapshot_and_missing_native_root_completes_and_retries() {
    // 1. Preview and direct clean succeed when retired snapshot is intact and native root moved.
    let state = PendingAssets::new(false);
    let f = &state.f;
    let _saved_asset = state.clear_conflict();
    assert!(owner(f)["retired"].is_object(), "{}", owner(f));
    let root = f.data.join(ROOT);
    let saved_root = f.sandbox.join("moved native root");
    fs::rename(&root, &saved_root).unwrap();

    let before = snapshot(&f.sandbox.0);
    report(f, CLEAN, 0, true);
    assert_eq!(snapshot(&f.sandbox.0), before);

    let cleaned = report(f, CLEAN, 0, false);
    assert_eq!(cleaned["profiles"][0]["cleanup"], "cleaned", "{cleaned}");
    let record = owner(f);
    assert_eq!(record["state"], "idle", "{record}");
    assert!(record["retired"].is_null(), "{record}");
    assert!(record["root_id"].is_null(), "{record}");
    assert!(saved_root.is_dir());
    success(&f.manage(APPLY));

    // 2. Clean records Kind::Clean while keeping root_id intact through retired cleanup and retry.
    let state = PendingAssets::new(true);
    let f = &state.f;
    let _saved_asset = state.clear_conflict();
    let initial_root_id = owner(f)["root_id"].clone();
    assert!(owner(f)["retired"].is_object(), "{}", owner(f));
    let compiled = overlay(f, PROFILE, &state.cwd);
    let saved_overlay = f.sandbox.join("saved overlay during clean retry");
    replace_output(&compiled, &saved_overlay);
    let root = f.data.join(ROOT);
    let saved_root = f.sandbox.join("moved native root 2");
    fs::rename(&root, &saved_root).unwrap();

    // First clean persists Kind::Clean, prunes retired cleanly with original root_id, then stops on replaced overlay.
    let failed_clean = report(f, CLEAN, 1, false);
    assert!(
        failed_clean["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["code"] == "cleanup_failed"),
        "{failed_clean}"
    );
    let pending_owner = owner(f);
    assert_eq!(pending_owner["state"], "publishing", "{pending_owner}");
    assert_eq!(
        pending_owner["transaction"]["kind"], "clean",
        "{pending_owner}"
    );
    assert!(pending_owner["retired"].is_null(), "{pending_owner}");
    assert_eq!(pending_owner["root_id"], initial_root_id, "{pending_owner}");

    // Restore original overlay and retry clean to completion.
    fs::remove_file(&compiled).unwrap();
    fs::rename(&saved_overlay, &compiled).unwrap();
    let retried = report(f, CLEAN, 0, false);
    assert_eq!(retried["profiles"][0]["cleanup"], "cleaned", "{retried}");
    let record = owner(f);
    assert_eq!(record["state"], "idle", "{record}");
    assert!(record["retired"].is_null(), "{record}");
    assert!(record["root_id"].is_null(), "{record}");
    assert!(saved_root.is_dir());
}
