use super::*;

const AUDIT: &str = "assets/skills/env-audit/SKILL.md";
const GUIDE: &str = "assets/skills/configure-env/SKILL.md";
const PLAYBOOK: &str = "playbooks/orchestrators/t3-code.md";
const STARTER: &[&str] = &["init", PROFILE, "--host", "pi", "--no-input", "--starter"];
const SKILL: &str = "--skill";
const PROMPT: &str = "--prompt-template";
const RULE: &str = "--append-system-prompt";
const NO_SKILLS: &str = "--no-skills";
const NO_PROMPTS: &str = "--no-prompt-templates";

fn install_argv_pi(fixture: &Fixture) {
    executable(
        &fixture.tools.join(SELECTED_PI),
        "#!/bin/sh\nfor arg do printf '%s\\000' \"$arg\"; done\n",
    );
}

fn fixture_with_pi() -> Fixture {
    let fixture = Fixture::new();
    fixture.init();
    install_argv_pi(&fixture);
    fixture
}

fn write_source(fixture: &Fixture, path: impl AsRef<Path>, text: impl AsRef<[u8]>) {
    write(&fixture.config.join(path), text);
}

fn argv(command: &mut Command) -> Vec<String> {
    let output = run(command);
    success(&output);
    String::from_utf8(output.stdout)
        .unwrap()
        .split_terminator('\0')
        .map(str::to_owned)
        .collect()
}

fn launch(fixture: &Fixture) -> Vec<String> {
    argv(&mut fixture.sandbox.command(fixture.entry()))
}

fn published_paths(fixture: &Fixture, args: &[String], flag: &str) -> Vec<PathBuf> {
    args.iter()
        .enumerate()
        .filter(|(_, arg)| arg.as_str() == flag)
        .map(|(index, _)| {
            let path = PathBuf::from(&args[index + 1]);
            assert!(path.is_absolute(), "{flag}: {path:?}");
            let resolved =
                fs::canonicalize(&path).unwrap_or_else(|error| panic!("{flag}: {path:?}: {error}"));
            assert!(resolved.starts_with(&fixture.data), "{flag}: {resolved:?}");
            path
        })
        .collect()
}

fn discovery_disabled(args: &[String], switch: &str, resource: &str) {
    let disabled = args
        .iter()
        .position(|arg| arg == switch)
        .unwrap_or_else(|| panic!("missing {switch}: {args:?}"));
    assert!(
        args[..disabled].iter().all(|arg| arg != resource),
        "{args:?}"
    );
}

#[test]
fn starter_seeds_the_manifest_once_and_only_fills_missing_files() {
    let fixture = Fixture::new();
    success(&fixture.manage(STARTER));
    let manifest = fixture.config.join("config.toml");
    let seeded: toml::Value = toml::from_str(&fs::read_to_string(&manifest).unwrap()).unwrap();
    let expected: toml::Value = toml::from_str(
        r#"
        [common]
        skills = ["env-audit", "configure-env"]
        playbooks = ["orchestrators/t3-code"]
    "#,
    )
    .unwrap();
    for key in ["skills", "playbooks"] {
        assert_eq!(seeded["common"][key], expected["common"][key]);
    }

    let sources = [AUDIT, GUIDE, PLAYBOOK].map(|name| fixture.config.join(name));
    let originals = sources
        .each_ref()
        .map(|path| fs::read_to_string(path).unwrap());
    let edited_manifest = "[common]\nskills = []\n# My selection\n";
    write(&manifest, edited_manifest);
    let edited_skill = format!("{}\nLocal skill notes.\n", originals[0]);
    write(&sources[0], &edited_skill);
    for path in &sources[1..] {
        fs::remove_file(path).unwrap();
    }

    let output = fixture.manage(STARTER);
    success(&output);
    let hint = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(
        hint.contains("skills") && hint.contains("playbooks"),
        "{hint}"
    );
    assert_eq!(fs::read_to_string(&manifest).unwrap(), edited_manifest);
    assert_eq!(fs::read_to_string(&sources[0]).unwrap(), edited_skill);
    for (path, original) in sources[1..].iter().zip(&originals[1..]) {
        assert_eq!(&fs::read_to_string(path).unwrap(), original, "{path:?}");
    }

    fs::remove_file(&sources[0]).unwrap();
    success(&fixture.manage(STARTER));
    assert_eq!(fs::read_to_string(manifest).unwrap(), edited_manifest);
    assert_eq!(fs::read_to_string(&sources[0]).unwrap(), originals[0]);
}

#[test]
fn standalone_starter_launchers_deliver_the_playbook_and_local_override() {
    let fixture = Fixture::new();
    let binary = fixture.sandbox.join("standalone/pryce");
    fs::create_dir(binary.parent().unwrap()).unwrap();
    success(&run(fixture
        .sandbox
        .command("/bin/cp")
        .arg(PRYCE)
        .arg(&binary)));
    let manage = |args: &[&str]| {
        run(fixture
            .sandbox
            .command(&binary)
            .args(args)
            .arg("--config-dir")
            .arg(&fixture.config))
    };
    install_argv_pi(&fixture);
    success(&manage(STARTER));

    let base = "# T3 Code\n\n## command\n\nOriginal command.\n\n## environment\n\nOriginal environment.\n\n## recheck\n\nKeep this recheck.\n";
    let local = "## command\n\nLocal command.\n\n## environment\n\nSKIP\n\n## extras\n\nAppend this exception.\n";
    let playbook = fixture.config.join(PLAYBOOK);
    write(&playbook, base);
    write(&playbook.with_extension("local.md"), local);
    success(&manage(&["apply", PROFILE]));
    fs::rename(&fixture.config, fixture.sandbox.join("archived sources")).unwrap();

    let args = argv(
        fixture
            .sandbox
            .command(PROFILE)
            .env("PATH", &fixture.bin)
            .args(["--mode", "rpc"]),
    );
    assert_eq!(
        argv(
            fixture
                .sandbox
                .command(fixture.entry())
                .args(["--mode", "rpc"])
        ),
        args
    );
    assert!(args.windows(2).any(|pair| pair == ["--mode", "rpc"]));
    discovery_disabled(&args, NO_SKILLS, SKILL);

    let skills = published_paths(&fixture, &args, SKILL);
    assert_eq!(skills.len(), 2, "{args:?}");
    let relative = format!("../../../{PLAYBOOK}");
    for (skill, suffix) in skills.iter().zip([AUDIT, GUIDE]) {
        assert!(skill.ends_with(suffix), "{skill:?}");
        let text = fs::read_to_string(skill).unwrap();
        assert!(text.contains(&relative) && text.contains("SKIP"), "{text}");
        let published = skill.parent().unwrap().join(&relative);
        let published_base = fs::read_to_string(&published).unwrap();
        let companion = published.with_extension("local.md");
        if companion.is_file() {
            assert_eq!(published_base, base);
            assert_eq!(fs::read_to_string(companion).unwrap(), local);
        } else {
            for section in [
                "Local command.",
                "Keep this recheck.",
                "Append this exception.",
            ] {
                assert!(published_base.contains(section), "{published_base}");
            }
            for replaced in ["Original command.", "Original environment."] {
                assert!(!published_base.contains(replaced), "{published_base}");
            }
        }
    }
}

#[test]
fn unspecified_discovery_keeps_native_defaults() {
    let fixture = fixture_with_pi();
    success(&fixture.manage(&["apply", PROFILE]));
    let args = launch(&fixture);
    for flag in [NO_SKILLS, NO_PROMPTS, SKILL, PROMPT, RULE] {
        assert!(!args.iter().any(|arg| arg == flag), "{args:?}");
    }
}

#[test]
fn empty_lists_disable_only_the_selected_discovery() {
    for (list, disabled, untouched) in [
        ("skills", NO_SKILLS, NO_PROMPTS),
        ("prompts", NO_PROMPTS, NO_SKILLS),
    ] {
        let fixture = fixture_with_pi();
        write_source(&fixture, "config.toml", format!("[common]\n{list} = []\n"));
        success(&fixture.manage(&["apply", PROFILE]));
        let args = launch(&fixture);
        assert!(args.iter().any(|arg| arg == disabled), "{args:?}");
        for flag in [untouched, SKILL, PROMPT, RULE] {
            assert!(!args.iter().any(|arg| arg == flag), "{args:?}");
        }
    }
}

fn assets_in_order(
    fixture: &Fixture,
    args: &[String],
    ids: [&str; 2],
    marker: &str,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for (switch, flag) in [(NO_SKILLS, SKILL), (NO_PROMPTS, PROMPT)] {
        discovery_disabled(args, switch, flag);
        let paths = published_paths(fixture, args, flag);
        assert_eq!(paths.len(), ids.len(), "{args:?}");
        for (path, id) in paths.iter().zip(ids) {
            let suffix = if flag == SKILL {
                format!("assets/skills/{id}/SKILL.md")
            } else {
                format!("assets/prompts/{id}.md")
            };
            assert!(path.ends_with(suffix), "{path:?}");
            let kind = if flag == SKILL { "skill" } else { "prompt" };
            assert!(
                fs::read_to_string(path)
                    .unwrap()
                    .contains(&format!("{marker} {id} {kind}"))
            );
        }
        files.extend(paths);
    }
    let rules = published_paths(fixture, args, RULE);
    let text = rules
        .iter()
        .map(|path| fs::read_to_string(path).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let first = format!("{marker} {} rule", ids[0]);
    let second = format!("{marker} {} rule", ids[1]);
    let (_, rest) = text
        .split_once(&first)
        .unwrap_or_else(|| panic!("{text:?}"));
    assert!(rest.contains(&second), "{text:?}");
    assert!(!text.contains("alpha rule"), "{text:?}");
    assert!(
        !args.iter().any(|arg| arg == "--no-context-files"),
        "{args:?}"
    );
    files.extend(rules);
    files
}

#[test]
fn lists_reorder_and_reapply_retains_the_previous_asset_bytes() {
    let fixture = fixture_with_pi();
    let selection =
        |table, list| format!("[{table}]\nskills = {list}\nprompts = {list}\nrules = {list}\n");
    let common = selection("common", "['alpha', 'bravo']");
    let delta = selection("settings", "{ remove = ['alpha'], add = ['charlie'] }");
    write_source(&fixture, "config.toml", common);
    write_source(&fixture, PROFILE_TOML, format!("host = 'pi'\n{delta}"));

    let write_assets = |id, marker| {
        let skill =
            format!("---\nname: {id}\ndescription: Synthetic skill\n---\n\n{marker} {id} skill\n");
        write_source(&fixture, format!("assets/skills/{id}/SKILL.md"), skill);
        for (directory, kind) in [("prompts", "prompt"), ("rules", "rule")] {
            let path = format!("assets/{directory}/{id}.md");
            write_source(&fixture, path, format!("{marker} {id} {kind}\n"));
        }
    };
    for id in ["alpha", "bravo", "charlie"] {
        write_assets(id, "old");
    }
    success(&fixture.manage(&["apply", PROFILE]));
    let initial = launch(&fixture);
    let files = assets_in_order(&fixture, &initial, ["bravo", "charlie"], "old");
    let previous: Vec<_> = files.iter().map(|path| fs::read(path).unwrap()).collect();

    for id in ["bravo", "charlie"] {
        write_assets(id, "new");
    }
    let reordered = selection("settings", "['charlie', 'bravo']");
    write_source(&fixture, "profiles/pi-work.local.toml", reordered);
    assert_eq!(launch(&fixture), initial);
    assets_in_order(&fixture, &initial, ["bravo", "charlie"], "old");

    success(&fixture.manage(&["apply", PROFILE]));
    let current = launch(&fixture);
    assets_in_order(&fixture, &current, ["charlie", "bravo"], "new");
    for (path, previous) in files.iter().zip(previous) {
        assert_eq!(fs::read(path).unwrap(), previous, "{path:?}");
    }
}

fn configure_asset_paths(fixture: &Fixture) {
    fixture.configured(&format!(
        "data_dir = {:?}\ntools_dir = {:?}\nbin_dir = {:?}\n",
        fixture.data, fixture.tools, fixture.bin
    ));
    write_source(fixture, "config.toml", "[common]\nprompts = ['sample']\n");
    write_source(fixture, "assets/prompts/sample.md", "Sample prompt\n");
}

#[test]
fn asset_publication_allows_shared_tool_and_data_parents() {
    for nested_data in [false, true] {
        let mut fixture = fixture_with_pi();
        fixture.data = if nested_data {
            fixture.tools.join("profile data")
        } else {
            fixture.tools.clone()
        };
        configure_asset_paths(&fixture);
        let tools = fixture.tools.join("pi");
        let installed = snapshot(&tools);
        let before = snapshot(&fixture.sandbox.0);
        let preview = fixture.manage(&["apply", PROFILE, "--dry-run"]);
        assert_eq!(snapshot(&fixture.sandbox.0), before);
        let applied = fixture.manage(&["apply", PROFILE]);
        assert!(
            preview.status.success() && applied.status.success(),
            "data_dir {:?}, tools_dir {:?}: preview {preview:?}, apply {applied:?}",
            fixture.data,
            fixture.tools
        );

        let paths = published_paths(&fixture, &launch(&fixture), PROMPT);
        let [published] = paths.as_slice() else {
            panic!("{paths:?}");
        };
        assert!(!published.starts_with(&tools), "{published:?}");
        assert_eq!(fs::read_to_string(published).unwrap(), "Sample prompt\n");
        let native = native_state(&fixture.data);
        let saved_native = snapshot(&native);
        success(&fixture.manage(&["clean", PROFILE]));
        absent(published);
        assert_eq!(snapshot(&tools), installed);
        assert_eq!(snapshot(&native), saved_native);
    }
}

#[test]
fn asset_publication_refuses_tool_and_source_tree_collisions() {
    for conflict in ["tools", "sources"] {
        let mut fixture = fixture_with_pi();
        fixture.data = if conflict == "tools" {
            fixture.tools.join("pi/current/profile data")
        } else {
            fixture.config.join("assets/profile data")
        };
        configure_asset_paths(&fixture);
        let before = snapshot(&fixture.sandbox.0);
        for args in [&["apply", PROFILE, "--dry-run"][..], &["apply", PROFILE]] {
            let output = fixture.manage(args);
            failure(&output);
            let error = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
            assert!(
                error.contains("asset")
                    && ["overlap", "conflict", "invalid", "collid"]
                        .iter()
                        .any(|word| error.contains(word)),
                "{conflict}: {error}"
            );
            assert_eq!(snapshot(&fixture.sandbox.0), before, "{conflict}: {args:?}");
        }
    }
}

#[test]
fn expired_asset_conflict_keeps_the_new_version_and_retries_cleanup_only() {
    let fixture = fixture_with_pi();
    write_source(
        &fixture,
        "config.toml",
        "[common]\nprompts = ['owned', 'copy']\n",
    );
    let set_revision = |revision| {
        for id in ["owned", "copy"] {
            write_source(
                &fixture,
                format!("assets/prompts/{id}.md"),
                format!("{revision} {id} prompt\n"),
            );
        }
    };
    let apply = || fixture.manage(&["apply", PROFILE]);
    let published = || published_paths(&fixture, &launch(&fixture), PROMPT);

    set_revision("First");
    success(&apply());
    let native = native_state(&fixture.data);
    let saved_native = snapshot(&native);
    let first = published();
    let [old_owned, old_copy] = first.as_slice() else {
        panic!("{first:?}");
    };
    set_revision("Second");
    success(&apply());
    let previous = published();
    let previous_files: Vec<_> = previous.iter().map(|path| snapshot(path)).collect();

    let saved_original = fixture.sandbox.join("original expired prompt");
    let staged_copy = fixture.sandbox.join("same bytes replacement");
    fs::copy(old_copy, &staged_copy).unwrap();
    fs::rename(old_copy, &saved_original).unwrap();
    fs::rename(&staged_copy, old_copy).unwrap();
    assert_eq!(
        fs::read(old_copy).unwrap(),
        fs::read(&saved_original).unwrap()
    );
    assert_ne!(
        fs::metadata(old_copy).unwrap().ino(),
        fs::metadata(&saved_original).unwrap().ino()
    );
    let replacement = snapshot(old_copy);
    let unrelated = old_owned.with_file_name("user-note.md");
    write(&unrelated, "User's own notes\n");
    let user_file = snapshot(&unrelated);

    set_revision("Third");
    let failed = apply();
    assert!(
        failed.status.code().is_some_and(|code| code != 0),
        "{failed:?}"
    );
    let current = published();
    assert_ne!(current, previous);
    assert_eq!(current.len(), 2);
    for (path, id) in current.iter().zip(["owned", "copy"]) {
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            format!("Third {id} prompt\n")
        );
    }
    for (path, saved) in previous.iter().zip(previous_files) {
        assert_eq!(snapshot(path), saved, "{path:?}");
    }
    assert_eq!(snapshot(old_copy), replacement);
    let live_files: Vec<_> = current
        .iter()
        .chain(&previous)
        .chain([&fixture.entry()])
        .map(|path| (path.clone(), snapshot(path)))
        .collect();

    let before = snapshot(&fixture.sandbox.0);
    let preview = fixture.manage(&["apply", PROFILE, "--dry-run"]);
    assert!(preview.status.code().is_some(), "{preview:?}");
    assert_eq!(snapshot(&fixture.sandbox.0), before);

    set_revision("Fourth");
    let blocked = apply();
    assert!(
        blocked.status.code().is_some_and(|code| code != 0),
        "{blocked:?}"
    );
    assert!(
        String::from_utf8_lossy(&blocked.stderr).contains(old_copy.to_str().unwrap()),
        "{blocked:?}"
    );
    assert_eq!(published(), current);
    assert_eq!(snapshot(old_copy), replacement);

    let saved_copy = fixture.sandbox.join("saved replacement");
    fs::rename(old_copy, &saved_copy).unwrap();
    fs::rename(saved_original, old_copy).unwrap();
    let moved_replacement = snapshot(&saved_copy);
    set_revision("Third");
    let sources = snapshot(&fixture.config);
    success(&apply());
    assert_eq!(published(), current);
    absent(old_copy);
    absent(old_owned);
    for (path, saved) in live_files {
        assert_eq!(snapshot(&path), saved, "{path:?}");
    }
    assert_eq!(snapshot(&saved_copy), moved_replacement);
    assert_eq!(snapshot(&unrelated), user_file);
    assert_eq!(snapshot(&native), saved_native);
    assert_eq!(snapshot(&fixture.config), sources);
    let cleaned = snapshot(&fixture.sandbox.0);
    success(&apply());
    assert_eq!(snapshot(&fixture.sandbox.0), cleaned);

    let diagnostic = String::from_utf8_lossy(&failed.stderr);
    let report = format!("{}\n{diagnostic}", String::from_utf8_lossy(&failed.stdout));
    let lower = report.to_ascii_lowercase();
    let mentions = |phrases: &[&str]| phrases.iter().any(|phrase| lower.contains(phrase));
    assert!(
        diagnostic.contains(old_copy.to_str().unwrap())
            && mentions(&[
                "published",
                "active",
                "in effect",
                "took effect",
                "current",
                "live",
                "updated"
            ])
            && mentions(&["clean", "prun", "remov"])
            && mentions(&["fail", "conflict", "incomplete", "cannot", "could not"])
            && mentions(&["move", "rename"])
            && lower
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .any(|word| word == "apply"),
        "expected the new publication, cleanup conflict, and apply retry to be reported: {report}"
    );
}

#[test]
fn apply_rejects_escape_heavy_asset_updates_before_writing() {
    let fixture = fixture_with_pi();
    write_source(&fixture, "config.toml", "[common]\nprompts = ['sample']\n");
    let source = "assets/prompts/sample.md";
    // Each generation has 72 KiB of text, but escaping both generations doubles the size.
    let escaped = "\"\n".repeat(36 * 1024);
    let original = format!("Original\n{escaped}");
    write_source(&fixture, source, &original);
    success(&fixture.manage(&["apply", PROFILE]));
    native_state(&fixture.data);
    let initial = launch(&fixture);
    let paths = published_paths(&fixture, &initial, PROMPT);
    let [published] = paths.as_slice() else {
        panic!("{paths:?}");
    };

    let updated = format!("Updated\n{escaped}");
    write_source(&fixture, source, &updated);
    let before = snapshot(&fixture.sandbox.0);
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);
    assert_eq!(launch(&fixture), initial);
    assert!(fs::read_to_string(published).unwrap() == original);

    let plain = "a".repeat(updated.len());
    write_source(&fixture, source, &plain);
    success(&fixture.manage(&["apply", PROFILE]));
    let current = launch(&fixture);
    let paths = published_paths(&fixture, &current, PROMPT);
    let [published] = paths.as_slice() else {
        panic!("{paths:?}");
    };
    assert!(fs::read_to_string(published).unwrap() == plain);
}

#[test]
fn prompt_size_preflight_and_show_distinguish_capacity_from_unreadable_sources() {
    const LIMIT: usize = 256 * 1024;
    const PROMPT_SOURCE: &str = "assets/prompts/sample.md";
    let oversized = "a".repeat(LIMIT + 1);
    let capacity_error = |report: &str| {
        let report = report.to_ascii_lowercase();
        report.contains("asset")
            && report.contains("size limit")
            && ["reduce", "smaller", "fewer"]
                .iter()
                .any(|word| report.contains(word))
    };

    for case in ["two files", "exact limit", "symlink", "one file"] {
        let fixture = fixture_with_pi();
        configure_asset_paths(&fixture);
        success(&fixture.manage(&["apply", PROFILE]));
        match case {
            "two files" => {
                write_source(&fixture, PROMPT_SOURCE, &oversized[..LIMIT / 2]);
                write_source(&fixture, "assets/prompts/extra.md", &oversized[LIMIT / 2..]);
                write_source(
                    &fixture,
                    "config.toml",
                    "[common]\nprompts = ['sample', 'extra']\n",
                );
            }
            "exact limit" => write_source(&fixture, PROMPT_SOURCE, &oversized[..LIMIT]),
            "symlink" => {
                let target = fixture.sandbox.join("oversized prompt");
                write(&target, &oversized);
                let source = fixture.config.join(PROMPT_SOURCE);
                fs::remove_file(&source).unwrap();
                symlink(target, source).unwrap();
            }
            "one file" => write_source(&fixture, PROMPT_SOURCE, &oversized),
            _ => unreachable!(),
        }

        let before = snapshot(&fixture.sandbox.0);
        let apply_reports =
            [&["apply", PROFILE, "--dry-run"][..], &["apply", PROFILE]].map(|args| {
                let output = fixture.manage(args);
                failure(&output);
                assert_eq!(snapshot(&fixture.sandbox.0), before, "{case}: {args:?}");
                String::from_utf8(output.stderr).unwrap()
            });

        fs::rename(
            fixture.bin.join(LOCATOR),
            fixture.sandbox.join("saved locator"),
        )
        .unwrap();
        let damaged = snapshot(&fixture.sandbox.0);
        let output = fixture.manage(&["show", PROFILE]);
        failure(&output);
        assert_eq!(snapshot(&fixture.sandbox.0), damaged, "{case}: show");
        let report = String::from_utf8(output.stderr).unwrap();
        let (summary, diagnostics) = report
            .split_once("\npryce: ")
            .unwrap_or_else(|| panic!("{case}: {report}"));
        let (publication, source) = diagnostics.split_once('\n').unwrap_or((diagnostics, ""));
        assert!(
            publication.contains("locator") && publication.contains("missing"),
            "{case}: {report}"
        );

        let [preview, apply] = apply_reports.each_ref().map(String::as_str);
        let valid = match case {
            "exact limit" => {
                summary.lines().any(|line| line == "Config: valid")
                    && [preview, apply]
                        .iter()
                        .all(|note| note.contains("ownership record") && note.contains("256 KiB"))
                    && !capacity_error(source)
            }
            "symlink" => {
                summary.lines().any(|line| line == "Config: unknown")
                    && [preview, apply, source]
                        .iter()
                        .all(|note| note.contains(PROMPT_SOURCE) && !capacity_error(note))
            }
            _ => {
                summary.lines().any(|line| line == "Config: invalid")
                    && [preview, apply, source].into_iter().all(capacity_error)
            }
        };
        assert!(
            valid,
            "{case}: unexpected size classification\npreview: {preview}apply: {apply}show: {report}"
        );
    }
}

#[test]
fn selection_limit_counts_assets_across_categories() {
    let fixture = fixture_with_pi();
    let ids: Vec<_> = (0..65).map(|index| format!("item-{index}")).collect();
    let prompts = &ids[..64];
    for (directory, selected) in [("prompts", prompts), ("rules", ids.as_slice())] {
        for id in selected {
            write_source(&fixture, format!("assets/{directory}/{id}.md"), "Fixture\n");
        }
    }
    let select = |rules: &[String]| {
        let manifest = format!("[common]\nprompts = {prompts:?}\nrules = {rules:?}\n");
        write_source(&fixture, "config.toml", manifest);
    };
    select(&ids[..64]);
    success(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(
        published_paths(&fixture, &launch(&fixture), PROMPT).len(),
        64
    );

    select(&ids);
    let before = snapshot(&fixture.sandbox.0);
    failure(&fixture.manage(&["apply", PROFILE]));
    assert_eq!(snapshot(&fixture.sandbox.0), before);
}

#[test]
fn selected_asset_symlinks_and_escaping_ids_are_refused() {
    let fixture = fixture_with_pi();
    let outside = fixture.sandbox.join("external");
    write(&outside.join("SKILL.md"), "External synthetic skill\n");
    write(&outside.join("rule.md"), "External synthetic rule\n");
    let linked_skill = fixture.config.join("assets/skills/linked");
    fs::create_dir_all(linked_skill.parent().unwrap()).unwrap();
    symlink(&outside, linked_skill).unwrap();
    let local_rule = fixture.config.join("assets/rules/local.md");
    write(&local_rule, "Local rule\n");
    symlink(local_rule, fixture.config.join("assets/rules/linked.md")).unwrap();

    write_source(&fixture, "config.toml", "[common]\nrules = ['local']\n");
    success(&fixture.manage(&["apply", PROFILE]));
    for selection in [
        "skills = ['linked']",
        "rules = ['linked']",
        "rules = ['../../../external/rule']",
    ] {
        write_source(&fixture, "config.toml", format!("[common]\n{selection}\n"));
        let before = snapshot(&fixture.sandbox.0);
        failure(&fixture.manage(&["apply", PROFILE]));
        assert_eq!(snapshot(&fixture.sandbox.0), before, "{selection}");
    }
}

#[test]
fn clean_preserves_user_replacements_and_removes_owned_asset_files() {
    let fixture = fixture_with_pi();
    write_source(
        &fixture,
        "config.toml",
        "[common]\nprompts = ['owned', 'copy', 'link']\n",
    );
    for id in ["owned", "copy", "link"] {
        write_source(
            &fixture,
            format!("assets/prompts/{id}.md"),
            format!("{id} prompt\n"),
        );
    }
    write_source(
        &fixture,
        "assets/prompts/unselected.md",
        "Unselected source\n",
    );
    success(&fixture.manage(&["apply", PROFILE]));
    let paths = published_paths(&fixture, &launch(&fixture), PROMPT);
    let [owned, copy, link] = paths.as_slice() else {
        panic!("{paths:?}")
    };
    let unmanaged = owned.with_file_name("unselected.md");
    write(&unmanaged, "Unregistered file\n");
    let before = snapshot(&fixture.sandbox.0);
    let preview = fixture.manage(&["clean", PROFILE, "--dry-run"]);
    success(&preview);
    let report = String::from_utf8_lossy(&preview.stdout);
    for path in &paths {
        assert!(report.contains(path.to_str().unwrap()), "{report}");
    }
    assert!(!report.contains("unselected.md"), "{report}");
    assert_eq!(snapshot(&fixture.sandbox.0), before);

    let original_inode = fs::metadata(copy).unwrap().ino();
    let replacement = copy.with_extension("replacement");
    fs::copy(copy, &replacement).unwrap();
    fs::rename(replacement, copy).unwrap();
    let replacement_inode = fs::metadata(copy).unwrap().ino();
    assert_ne!(replacement_inode, original_inode);

    let root = native_state(&fixture.data);
    let history = root.join("sessions/session.jsonl");
    fs::remove_file(link).unwrap();
    symlink(&history, link).unwrap();
    let native_before = snapshot(&root);
    let sources_before = snapshot(&fixture.config);
    let assert_conflicts = |output: Output| {
        failure(&output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        for path in [copy, link] {
            assert!(diagnostic.contains(path.to_str().unwrap()), "{output:?}");
        }
    };
    let before_preview = snapshot(&fixture.sandbox.0);
    assert_conflicts(fixture.manage(&["clean", PROFILE, "--dry-run"]));
    assert_eq!(snapshot(&fixture.sandbox.0), before_preview);

    assert_conflicts(fixture.manage(&["clean", PROFILE]));
    absent(&fixture.entry());
    absent(owned);
    assert_eq!(fs::metadata(copy).unwrap().ino(), replacement_inode);
    assert_eq!(fs::read_to_string(copy).unwrap(), "copy prompt\n");
    assert_eq!(fs::read_link(link).unwrap(), history);
    assert_eq!(snapshot(&root), native_before);
    assert_eq!(snapshot(&fixture.config), sources_before);

    fs::rename(copy, fixture.sandbox.join("saved prompt")).unwrap();
    fs::rename(link, fixture.sandbox.join("saved link")).unwrap();
    success(&fixture.manage(&["clean", PROFILE]));
    assert_eq!(
        fs::read_to_string(unmanaged).unwrap(),
        "Unregistered file\n"
    );
}
