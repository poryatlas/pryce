use super::*;
use serde_json::{Value, json};

const GUIDE: (&str, &str) = (
    "assets/skills/guide/SKILL.md",
    "---\nname: guide\ndescription: Fixture guide\n---\nGuide skill\n",
);
const NOTES: (&str, &str) = (
    "assets/skills/notes/SKILL.md",
    "---\nname: notes\ndescription: Fixture notes\n---\nNotes skill\n",
);
const PLAN: (&str, &str) = ("assets/prompts/plan.md", "Plan prompt\n");
const FIRST: (&str, &str) = ("assets/rules/first.md", "First rule\n");
const SECOND: (&str, &str) = ("assets/rules/second.md", "Second rule\n");

fn fixture() -> Fixture {
    let f = Fixture::new();
    f.init();
    executable(
        &f.tools.join(SELECTED_PI),
        "#!/bin/sh\nprintf '%s\\000' \"$PI_CODING_AGENT_DIR\" \"$@\"\n",
    );
    f
}

fn with_assets() -> Fixture {
    let f = fixture();
    for (path, contents) in [GUIDE, NOTES, PLAN, FIRST, SECOND] {
        write(&f.config.join(path), contents);
    }
    write(
        &f.config.join("config.toml"),
        "[common]\nskills = ['guide', 'notes']\nprompts = ['plan']\nrules = ['first', 'second']\n",
    );
    f
}

fn manage(f: &Fixture, action: &str) -> Command {
    let mut command = f.sandbox.command(PRYCE);
    command
        .args([action, PROFILE, "--config-dir"])
        .arg(&f.config);
    command
}

fn project(f: &Fixture, action: &str, cwd: &Path) -> Output {
    run(manage(f, action).arg("--project").arg(cwd))
}

fn launch(f: &Fixture, cwd: &Path) -> Command {
    let mut command = f.sandbox.command(f.entry());
    command.current_dir(cwd);
    command
}

fn pi_handoff(output: &Output) -> (&Path, Vec<&str>) {
    success(output);
    let mut fields = std::str::from_utf8(&output.stdout)
        .unwrap()
        .strip_suffix('\0')
        .unwrap()
        .split('\0');
    (Path::new(fields.next().unwrap()), fields.collect())
}

fn option_values<'a>(args: &[&'a str], option: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == option)
        .map(|pair| pair[1])
        .collect()
}

fn assert_assets(f: &Fixture, args: &[&str], option: &str, expected: &[(&str, &str)]) {
    let paths = option_values(args, option);
    assert_eq!(paths.len(), expected.len(), "{option}: {args:?}");
    for (path, (relative, contents)) in paths.into_iter().zip(expected) {
        let path = Path::new(path);
        assert!(path.is_absolute() && path.ends_with(relative), "{path:?}");
        assert_ne!(path, f.config.join(relative));
        assert_eq!(fs::read_to_string(path).unwrap(), *contents, "{path:?}");
    }
}

#[test]
fn nearest_project_gets_its_passive_resources_and_stales_after_asset_republish() {
    let f = with_assets();
    success(&f.manage(&["apply", PROFILE]));
    let parent = f.sandbox.join("outer project");
    let child = parent.join("nested project");
    write(
        &parent.join(".pryce.toml"),
        "[common]\nskills = ['guide']\nrules = ['second', 'first']\n",
    );
    write(
        &child.join(".pryce.toml"),
        "[profiles.pi-work]\nskills = { remove = ['guide'] }\nprompts = []\nrules = ['first']\n",
    );

    let root = f.data.join(ROOT);
    let native = [
        (
            root.join("settings.json"),
            r#"{"theme":"dark","defaultProjectTrust":"never"}"#,
        ),
        (
            root.join("mcp.json"),
            r#"{"mcpServers":{"native":{"command":"/bin/true"}}}"#,
        ),
        (
            child.join(".pi/mcp.json"),
            r#"{"mcpServers":{"project":{"command":"/bin/true"}}}"#,
        ),
        (child.join("AGENTS.md"), "Keep the project context.\n"),
    ];
    for (path, contents) in &native {
        write(path, contents);
    }
    let before: Vec<_> = native.iter().map(|(path, _)| snapshot(path)).collect();

    success(&project(&f, "apply", &parent));
    success(&project(&f, "apply", &child));
    let check_launch = |cwd: &Path, skills: &[(&str, &str)], prompts, rules| {
        let output = run(&mut launch(&f, cwd));
        let (agent_dir, args) = pi_handoff(&output);
        assert_eq!(agent_dir, root);
        for flag in ["--no-skills", "--no-prompt-templates"] {
            assert!(args.contains(&flag), "{args:?}");
        }
        for flag in [
            "--no-mcp",
            "--no-extensions",
            "--no-context-files",
            "--approve",
        ] {
            assert!(!args.contains(&flag), "{args:?}");
        }
        assert_assets(&f, &args, "--skill", skills);
        assert_assets(&f, &args, "--prompt-template", prompts);
        assert_assets(&f, &args, "--append-system-prompt", rules);
    };
    let updated_guide = GUIDE.1.replace("Guide skill", "Updated guide skill");
    write(&f.config.join(GUIDE.0), &updated_guide);
    let parent_rules = [SECOND, FIRST];
    check_launch(&parent, &[GUIDE], &[PLAN], &parent_rules);
    let child_skills = [NOTES];
    let child_rules = [FIRST];
    let check_child = || check_launch(&child, &child_skills, &[], &child_rules);
    check_child();

    success(&project(&f, "apply", &parent));
    check_launch(
        &parent,
        &[(GUIDE.0, &updated_guide)],
        &[PLAN],
        &parent_rules,
    );
    failure(&run(&mut launch(&f, &child)));
    success(&project(&f, "apply", &child));
    check_child();
    for ((path, _), before) in native.iter().zip(before) {
        assert_eq!(snapshot(path), before, "{path:?}");
    }
}

#[test]
fn each_project_layer_rejects_disallowed_resources_even_when_overridden() {
    let f = with_assets();
    write(
        &f.config.join("assets/skills/disabled/SKILL.md"),
        "---\nname: disabled\ndescription: Unselected fixture\n---\nDisabled skill\n",
    );
    for path in ["assets/prompts/disabled.md", "assets/rules/disabled.md"] {
        write(&f.config.join(path), "Disabled resource\n");
    }
    let cwd = f.sandbox.join("project");
    fs::create_dir(&cwd).unwrap();
    let report = project(&f, "show", &cwd);
    success(&report);
    let report = std::str::from_utf8(&report.stdout).unwrap();
    let id = report
        .lines()
        .find_map(|line| line.strip_prefix("Project ID: "))
        .expect("show --project reports the project ID");
    let shared = cwd.join(".pryce.toml");
    let local = f.config.join("projects").join(format!("{id}.toml"));
    let allowed = "skills = ['guide']\nprompts = ['plan']\nrules = ['first']\n";

    for disallowed in [
        "skills = ['disabled']",
        "prompts = { add = ['disabled'] }",
        "rules = { remove = ['disabled'] }",
        "skills = ['assets/skills/guide/SKILL.md']",
        "rules = [{ content = 'inline rule' }]",
        "playbooks = ['orchestrators/t3-code']",
        "mcp = ['project-server']",
    ] {
        write(&shared, format!("[common]\n{disallowed}\n"));
        write(&local, format!("[common]\n{allowed}"));
        let output = project(&f, "apply", &cwd);
        assert!(
            !output.status.success(),
            "L5 accepted {disallowed}: {output:?}"
        );

        write(&shared, format!("[common]\n{allowed}"));
        write(
            &local,
            format!("[common]\n{disallowed}\n[profiles.pi-work]\n{allowed}"),
        );
        let output = project(&f, "apply", &cwd);
        assert!(
            !output.status.success(),
            "L6 accepted {disallowed}: {output:?}"
        );
    }

    write(&local, "[profiles.pi-work]\nskills = []\n");
    success(&project(&f, "apply", &cwd));
    let output = run(&mut launch(&f, &cwd));
    let (_, args) = pi_handoff(&output);
    assert!(args.contains(&"--no-skills"), "{args:?}");
    assert_assets(&f, &args, "--skill", &[]);
}

const WORK: &str = r#"
[accounts.work]
provider = 'fixture-work'
protocol = 'openai-completions'
base_url = 'http://127.0.0.1:1/v1'
mode = 'env'
key_env = 'FIXTURE_WORK_KEY'
"#;
const MODEL: &str = "[models.work]\nid = 'shared-id'\naccount = 'work'\n";
const CUSTOM: &str = "reasoning = true\nthinkingLevelMap = { medium = 'high' }\n\
    compat = { supportsStore = false, maxTokensField = 'max_tokens' }\n";

fn models(root: &Path) -> Value {
    serde_json::from_slice(&fs::read(root.join("models.json")).unwrap()).unwrap()
}

#[test]
fn compat_and_thinking_map_reach_only_the_native_model_row() {
    let f = fixture();
    f.configured(&format!("{LOCAL_TOML}{WORK}"));
    let source = f.config.join("config.toml");
    let plain = "[models.plain]\nid = 'plain-id'\naccount = 'work'\n";
    let selection = "[common]\nmodel = 'work'\nmodels = ['work', 'plain']\n";
    write(&source, format!("{MODEL}{CUSTOM}{plain}{selection}"));
    let apply = || run(manage(&f, "apply").env("FIXTURE_WORK_KEY", "synthetic-work"));
    success(&apply());
    let root = f.data.join(ROOT);
    let published = models(&root);
    let provider = &published["providers"]["fixture-work"];
    let rows = provider["models"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.contains(&json!({"id": "plain-id"})), "{provider}");
    let configured = rows.iter().find(|row| row["id"] == "shared-id").unwrap();
    for (field, expected) in [
        ("reasoning", json!(true)),
        ("thinkingLevelMap", json!({"medium": "high"})),
        (
            "compat",
            json!({"supportsStore": false, "maxTokensField": "max_tokens"}),
        ),
    ] {
        assert_eq!(configured[field], expected, "{configured}");
        assert!(provider.get(field).is_none(), "{provider}");
    }

    let conflict = plain.replace("plain-id", "shared-id");
    write(&source, format!("{MODEL}{CUSTOM}{conflict}{selection}"));
    failure(&apply());
    assert_eq!(models(&root), published);
}

#[test]
fn unsupported_compat_thinking_and_identity_fields_are_rejected() {
    let f = fixture();
    f.configured(&format!("{LOCAL_TOML}{WORK}"));
    let source = f.config.join("config.toml");
    for invalid in [
        "compat = { maxTokensField = 'max_output_tokens' }",
        "compat = { supportsStore = 'false' }",
        "compat = { openRouterRouting = { only = ['elsewhere'] } }",
        "thinkingLevelMap = { medium = 'high' }",
        "reasoning = true\nthinkingLevelMap = { medium = 'invalid' }",
        "reasoning = true\nthinkingLevelMap = { invalid = 'high' }",
        "headers = { 'X-Fixture' = 'test' }",
        "baseUrl = 'http://127.0.0.1:2/v1'",
        "apiKey = 'synthetic-other'",
    ] {
        write(
            &source,
            format!("{MODEL}{invalid}\n[common]\nmodel = 'work'\n"),
        );
        let output = run(manage(&f, "apply").env("FIXTURE_WORK_KEY", "synthetic-work"));
        assert!(!output.status.success(), "accepted {invalid}: {output:?}");
    }
    let native = "[accounts.work]\nprovider = 'fixture-work'\nmode = 'native'\n";
    f.configured(&format!("{LOCAL_TOML}{native}"));
    write(
        &source,
        format!("{MODEL}{CUSTOM}[common]\nmodel = 'work'\n"),
    );
    failure(&f.manage(&["apply", PROFILE]));
}

#[test]
fn lost_optional_key_cannot_reuse_caller_key_or_switch_same_id_to_another_account() {
    let f = fixture();
    let extra = r#"
[accounts.extra]
provider = 'fixture-extra'
protocol = 'openai-completions'
base_url = 'http://127.0.0.1:2/v1'
mode = 'env'
key_env = 'FIXTURE_EXTRA_KEY'
"#;
    f.configured(&format!("{LOCAL_TOML}{WORK}{extra}"));
    write(
        &f.config.join("config.toml"),
        format!(
            "{MODEL}[models.extra]\nid = 'shared-id'\naccount = 'extra'\n\
             [common]\nmodel = 'work'\nmodels = ['work', 'extra']\n"
        ),
    );
    let apply = || {
        let mut command = manage(&f, "apply");
        command.env("FIXTURE_WORK_KEY", "synthetic-work");
        command
    };
    success(&run(apply().env("FIXTURE_EXTRA_KEY", "synthetic-extra")));
    let root = f.data.join(ROOT);
    let published = models(&root);
    let extra = &published["providers"]["fixture-extra"];
    assert_eq!(extra["models"][0]["id"], "shared-id");
    let saved_key_var = extra["apiKey"].as_str().unwrap().strip_prefix('$').unwrap();

    let mut command = launch(&f, &f.sandbox.0);
    command.env("FIXTURE_WORK_KEY", "synthetic-work");
    success(&run(command.env("FIXTURE_EXTRA_KEY", "synthetic-extra")));
    let lost = run(command
        .env_remove("FIXTURE_EXTRA_KEY")
        .env(saved_key_var, "synthetic-caller-value"));
    let assert_work_only = |output: &Output| {
        let (agent_dir, args) = pi_handoff(output);
        assert_eq!(option_values(&args, "--provider"), ["fixture-work"]);
        assert_eq!(option_values(&args, "--model"), ["shared-id"]);
        let providers = models(agent_dir);
        assert_eq!(
            providers["providers"]["fixture-work"]["models"][0]["id"],
            "shared-id"
        );
        assert!(
            providers["providers"].get("fixture-extra").is_none(),
            "{providers}"
        );
    };
    if lost.status.success() {
        assert_work_only(&lost);
    } else {
        failure(&lost);
    }
    assert_eq!(models(&root), published);

    success(&run(&mut apply()));
    assert_work_only(&run(
        launch(&f, &f.sandbox.0).env("FIXTURE_WORK_KEY", "synthetic-work")
    ));
}
