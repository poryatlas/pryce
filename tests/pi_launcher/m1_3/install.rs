use super::*;

const OTHER: &str = "pi-other";
const PACKAGE: &str = "@earendil-works/pi-coding-agent";
const REGISTRY: &str = "https://registry.npmjs.org/";
const NPM_NOISE: &str = "fixture-npm-private-output";
const FAKE_NPM: &str = r#"#!/bin/sh
set -eu
log=${0%/*}
IFS= read -r root < "$log/tool-root"
printf '%s\000' "$@" > "$log/argv.$$"
/usr/bin/env -0 > "$log/env.$$"
pwd -P > "$log/cwd.$$"
prefix=
while [ "$#" -gt 0 ]; do
    case "$1" in
        --prefix) prefix="$2"; shift ;;
        --prefix=*) prefix=${1#--prefix=} ;;
    esac
    shift
done
[ -n "$prefix" ] || exit 81
prefix=$(/usr/bin/realpath -m -- "$prefix")
case "$prefix/" in "$root/"*) ;; *) exit 81 ;; esac
dir=$prefix
while [ "$dir" != "$root" ]; do
    if [ -d "$dir" ]; then
        permissions=$(/usr/bin/stat -c %a "$dir")
        [ $((0$permissions & 077)) -ne 0 ] || break
    fi
    dir=${dir%/*}
done
[ "$dir" != "$root" ] || exit 83
IFS= read -r mode < "$log/mode"
if [ "$mode" = hold ]; then
    : > "$log/held"
    i=0
    while [ ! -f "$log/release" ]; do
        [ "$i" -lt 160 ] || exit 84
        i=$((i + 1))
        /bin/sleep 0.05
    done
fi
/bin/mkdir -p "$prefix/bin"
case "$mode" in
    missing) exit 0 ;;
    external)
        /bin/ln -s "$log/external-pi" "$prefix/bin/pi"
        exit 0
        ;;
    broken)
        /bin/ln -s missing "$prefix/bin/pi"
        exit 0
        ;;
esac
/bin/mkdir -p "$prefix/lib/package"
printf '%s\n' '#!/bin/sh' 'exec /usr/bin/env -0' > "$prefix/lib/package/pi.js"
/bin/ln -s ../lib/package/pi.js "$prefix/bin/pi"
[ "$mode" != nonexec ] || exit 0
/bin/chmod 700 "$prefix/lib/package/pi.js"
case "$mode" in
    failure)
        printf '%s\n' fixture-npm-private-output
        printf '%s\n' fixture-npm-private-output >&2
        exit 86
        ;;
    collision) /bin/ln -s user-missing "$root/current" ;;
esac
"#;

struct Installer<'a> {
    f: &'a Fixture,
    log: PathBuf,
}

impl<'a> Installer<'a> {
    fn new(f: &'a Fixture) -> Self {
        let log = f.sandbox.join("fixture commands");
        executable(&log.join("npm"), FAKE_NPM);
        executable(&log.join("external-pi"), PROBE_PI);
        write(
            &log.join("tool-root"),
            format!("{}\n", f.tools.join("pi").display()),
        );
        let installer = Self { f, log };
        installer.mode("good");
        installer
    }

    fn mode(&self, mode: &str) {
        write(&self.log.join("mode"), format!("{mode}\n"));
    }

    fn calls(&self) -> Vec<String> {
        fs::read_dir(&self.log)
            .unwrap()
            .map(|p| p.unwrap().file_name().into_string().unwrap())
            .filter_map(|name| name.strip_prefix("argv.").map(str::to_owned))
            .collect()
    }

    fn apply(&self, profile: &str) -> Command {
        manage(self.f, &["apply", profile, "--install"])
    }

    fn install(&self) -> Output {
        bounded(&mut self.apply(PROFILE))
    }
}

fn current(f: &Fixture) -> PathBuf {
    f.tools.join("pi/current")
}

#[test]
fn json_reports_installation_reuse_and_publication_independently() {
    let f = fixture();
    let npm = Installer::new(&f);
    let report = |args: &[&str], status, dry_run| {
        let output = bounded(npm.apply(PROFILE).args(args).arg("--json"));
        no_echo(&output, &[NPM_NOISE, REGISTRY]);
        let report = json_report(&output, "apply", status, dry_run);
        assert_eq!(report["profiles"].as_array().unwrap().len(), 1, "{report}");
        report["profiles"][0].clone()
    };
    let before = snapshot(&f.sandbox.0);
    let preview = report(&["--dry-run"], 0, true);
    assert_eq!(preview["installation"], "would_install", "{preview}");
    assert_eq!(preview["publication"], "would_publish", "{preview}");
    assert_eq!(snapshot(&f.sandbox.0), before);

    npm.mode("failure");
    let failed = report(&[], 1, false);
    assert_eq!(failed["installation"], "failed", "{failed}");
    assert_no_publication(&f);

    npm.mode("good");
    let installed = report(&[], 0, false);
    assert_eq!(installed["installation"], "installed", "{installed}");
    assert_eq!(installed["publication"], "published", "{installed}");
    let before = snapshot(&f.sandbox.0);
    let reused = report(&[], 0, false);
    assert_eq!(reused["installation"], "reused", "{reused}");
    assert_eq!(reused["publication"], "current", "{reused}");
    assert_eq!(npm.calls().len(), 2);
    assert_eq!(snapshot(&f.sandbox.0), before);
}

fn assert_no_publication(f: &Fixture) {
    for path in [f.entry(), f.bin.join(LOCATOR), f.data.join(SPEC)] {
        absent(&path);
    }
}

fn owned_native_state(f: &Fixture, external: &Path) -> PathBuf {
    let current = current(f);
    executable(&external.join("bin/pi"), PROBE_PI);
    fs::create_dir_all(current.parent().unwrap()).unwrap();
    symlink(external, &current).unwrap();
    success(&call(f, &["apply", PROFILE]));
    success(&call(f, &["clean", PROFILE]));
    assert!(f.data.join(OWNER).is_file());
    assert_no_publication(f);
    fs::remove_file(current).unwrap();
    native_state(&f.data)
}

fn assert_rejected_for(output: &Output, subjects: &[&str]) {
    failure(output);
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    for subject in subjects {
        assert!(diagnostic.contains(subject), "{subject}: {output:?}");
    }
}

#[test]
fn install_preview_is_read_only_and_does_not_probe_or_run_children() {
    let f = fixture();
    let npm = Installer::new(&f);
    let proxy = Probe::new();
    let url = proxy.url("http");
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nexit 91\n");

    for fields in [
        format!("candidates = [{url:?}]"),
        format!("resolve_cmd = [{helper:?}, {marker:?}]"),
    ] {
        local_proxy(&f, &fields);
        let before = snapshot(&f.sandbox.0);
        let preview = bounded(
            npm.apply(PROFILE)
                .arg("--dry-run")
                .env("PRYCE_PROXY", SECRET),
        );
        success(&preview);
        no_echo(&preview, &[SECRET, &url]);
        assert_eq!(snapshot(&f.sandbox.0), before);
        proxy.untouched();
        absent(&marker);
        assert!(npm.calls().is_empty());
        assert_no_publication(&f);
    }

    let output = call(&f, &["apply", PROFILE]);
    failure(&output);
    assert!(npm.calls().is_empty());
    absent(&marker);
    assert_no_publication(&f);
}

#[test]
fn install_uses_only_global_proxy_and_private_npm_inputs() {
    let f = fixture();
    let npm = Installer::new(&f);
    let global = Probe::new();
    let per_profile = Probe::new();
    let global_url = global.url("http");
    let profile_url = per_profile.url("http");
    let (checkout, project_local) = project(&f);
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'route'\n{}no_proxy = 'install.fixture'\n",
        proxy_def("route", &global_url)
    ));
    write(&project_local, "[profiles.pi-work]\nproxy = 'off'\n");
    write(
        &f.config.join(LOCAL_PROFILE),
        format!(
            "[settings]\nproxy = 'route'\n{}",
            proxy_def("route", &profile_url)
        ),
    );

    let user_config = f.sandbox.join("synthetic home/.npmrc");
    let cwd_config = f.sandbox.join(".npmrc");
    write(&user_config, format!("fixture-auth={SECRET}\n"));
    write(&cwd_config, format!("fixture-auth={SECRET}\n"));
    let output = bounded(
        npm.apply(PROFILE)
            .arg("--project")
            .arg(&checkout)
            .env("PATH", "fixture commands")
            .env("PRYCE_PROXY", "off")
            .env("OPENAI_API_KEY", SECRET)
            .env("NPM_TOKEN", SECRET)
            .env("NODE_AUTH_TOKEN", SECRET)
            .env("NODE_OPTIONS", SECRET)
            .env("NPM_CONFIG_USERCONFIG", &user_config)
            .env("NPM_CONFIG_GLOBALCONFIG", &cwd_config)
            .env("NPM_CONFIG_REGISTRY", SECRET)
            .env("npm_config_prefix", SECRET)
            .env("HTTPS_PROXY", inherited("HTTPS_PROXY"))
            .env("NO_PROXY", "*")
            .env("T3_MCP_TRANSPORT", TRANSPORT),
    );
    success(&output);
    assert!(output.stderr.is_empty(), "{output:?}");
    no_echo(&output, &[SECRET, &global_url, &profile_url, NPM_NOISE]);
    global.connected();
    per_profile.untouched();

    let calls = npm.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let pid = &calls[0];
    let argv = fs::read_to_string(npm.log.join(format!("argv.{pid}"))).unwrap();
    let args: Vec<_> = argv.strip_suffix('\0').unwrap().split('\0').collect();
    assert_eq!(args.first(), Some(&"install"));
    for flag in ["--global", "--ignore-scripts", PACKAGE] {
        assert!(args.contains(&flag), "{args:?}");
    }
    let option = |name: &str| {
        args.iter().enumerate().find_map(|(index, arg)| {
            if *arg == name {
                args.get(index + 1).copied()
            } else {
                arg.strip_prefix(name)
                    .and_then(|tail| tail.strip_prefix('='))
            }
        })
    };
    assert_eq!(option("--registry"), Some(REGISTRY), "{args:?}");
    let prefix = Path::new(option("--prefix").unwrap());

    let vars = fs::read(npm.log.join(format!("env.{pid}"))).unwrap();
    let env = pairs(&vars);
    assert_named(&env, &global_url, Some("install.fixture"), true);
    for name in [
        "OPENAI_API_KEY",
        "NPM_TOKEN",
        "NODE_AUTH_TOKEN",
        "NODE_OPTIONS",
        "npm_config_prefix",
        "PRYCE_PROXY",
        "T3_MCP_TRANSPORT",
    ] {
        assert!(!env.contains_key(name), "{name}: {env:?}");
    }
    assert_ne!(env.get("NPM_CONFIG_REGISTRY"), Some(&SECRET));
    for (flag, option_name, env_name) in [
        ("--no-audit", "--audit", "NPM_CONFIG_AUDIT"),
        ("--no-fund", "--fund", "NPM_CONFIG_FUND"),
    ] {
        assert!(
            args.contains(&flag)
                || option(option_name) == Some("false")
                || matches!(env.get(env_name), Some(&"false" | &"0")),
            "{flag}: {args:?} {env:?}"
        );
    }
    let cwd = fs::read_to_string(npm.log.join(format!("cwd.{pid}"))).unwrap();
    let under_tools = f.tools.join("pi");
    assert!(prefix.starts_with(&under_tools), "{prefix:?}");
    let paths = [
        Path::new(env["HOME"]),
        Path::new(env["NPM_CONFIG_CACHE"]),
        Path::new(cwd.trim_end_matches('\n')),
        Path::new(env["NPM_CONFIG_USERCONFIG"]),
        Path::new(env["NPM_CONFIG_GLOBALCONFIG"]),
    ];
    for (index, path) in paths.iter().enumerate() {
        assert!(path.starts_with(&under_tools), "{path:?}");
        assert!(!paths[..index].contains(path), "{paths:?}");
    }
    assert_eq!(
        fs::read_to_string(user_config).unwrap(),
        format!("fixture-auth={SECRET}\n")
    );
    assert_eq!(
        fs::read_to_string(cwd_config).unwrap(),
        format!("fixture-auth={SECRET}\n")
    );
    assert_off(&bounded(&mut launch(&f, &checkout)));
    assert_named(
        &host_env(&bounded(&mut launch(&f, &f.sandbox.0))),
        &profile_url,
        None,
        true,
    );
    per_profile.connected();

    let before = snapshot(&f.sandbox.0);
    success(&bounded(npm.apply(PROFILE).arg("--project").arg(&checkout)));
    assert_eq!(npm.calls(), calls);
    assert_eq!(snapshot(&f.sandbox.0), before);
    global.untouched();
}

#[test]
fn install_refuses_broken_current_and_conflicts_before_calling_npm() {
    let f = fixture();
    let npm = Installer::new(&f);
    let current = current(&f);
    let external = f.sandbox.join("external tool");
    let root = owned_native_state(&f, &external);
    let native_before = snapshot(&root);

    f.configured(&format!(
        "{LOCAL_TOML}[hosts.pi]\nexecutable = '../fixture commands/missing-pi'\n"
    ));
    assert_rejected_for(&npm.install(), &["executable", "missing-pi"]);
    f.configured(LOCAL_TOML);
    write(
        &f.config.join(PROFILE_TOML),
        "host = 'pi'\nunknown = true\n",
    );
    assert_rejected_for(&npm.install(), &["Profile", "TOML"]);
    write(&f.config.join(PROFILE_TOML), "host = 'pi'\n");
    write(&f.entry(), "user launcher\n");
    assert_rejected_for(&npm.install(), &["launcher"]);
    assert_eq!(fs::read_to_string(f.entry()).unwrap(), "user launcher\n");
    fs::remove_file(f.entry()).unwrap();
    absent(&current);

    write(&current.join("unmanaged"), "existing installation\n");
    let old_current = snapshot(&current);
    assert_rejected_for(&npm.install(), &["current", "--install"]);
    assert_eq!(snapshot(&current), old_current);
    fs::remove_dir_all(&current).unwrap();
    symlink("missing-user-installation", &current).unwrap();
    assert_rejected_for(&npm.install(), &["current", "--install"]);
    assert_eq!(
        fs::read_link(&current).unwrap(),
        Path::new("missing-user-installation")
    );
    assert_no_publication(&f);
    assert!(npm.calls().is_empty());

    // An already working default may belong to the user and live outside tools_dir.
    fs::remove_file(&current).unwrap();
    symlink(&external, &current).unwrap();
    let old_current = snapshot(&current);
    let external_before = snapshot(&external);
    success(&npm.install());
    success(&call(&f, &["clean", PROFILE]));
    assert!(npm.calls().is_empty());
    assert_eq!(snapshot(&current), old_current);
    assert_eq!(snapshot(&external), external_before);
    assert_eq!(snapshot(&root), native_before);
}

#[test]
fn failed_npm_or_unowned_entry_does_not_publish_and_can_retry() {
    let f = fixture();
    let npm = Installer::new(&f);
    let current = current(&f);
    let root = owned_native_state(&f, &f.sandbox.join("external tool"));
    let before = snapshot(&root);
    let external = snapshot(&npm.log.join("external-pi"));
    let modes = [
        "failure",
        "missing",
        "nonexec",
        "external",
        "broken",
        "collision",
    ];
    for (index, mode) in modes.iter().enumerate() {
        npm.mode(mode);
        let output = npm.install();
        failure(&output);
        no_echo(&output, &[NPM_NOISE, SECRET]);
        assert_eq!(npm.calls().len(), index + 1, "{mode}");
        assert_no_publication(&f);
        if *mode == "collision" {
            assert_eq!(fs::read_link(&current).unwrap(), Path::new("user-missing"));
            fs::remove_file(&current).unwrap();
        } else {
            absent(&current);
        }
        assert_eq!(snapshot(&root), before);
        assert_eq!(snapshot(&npm.log.join("external-pi")), external);
    }

    npm.mode("good");
    success(&npm.install());
    assert!(f.tools.join(SELECTED_PI).is_file());
    assert_eq!(npm.calls().len(), modes.len() + 1);
    let launcher = snapshot(&f.bin);
    if fs::symlink_metadata(&current).unwrap().is_symlink() {
        fs::remove_file(&current).unwrap();
    } else {
        fs::remove_dir_all(&current).unwrap();
    }
    failure(&bounded(&mut launch(&f, &f.sandbox.0)));
    assert_eq!(npm.calls().len(), modes.len() + 1);
    let mut repair = npm.apply(PROFILE);
    repair.env("NPM_TOKEN", SECRET);
    for key in PROXY_KEYS {
        repair.env(key, inherited(key));
    }
    let mut old_calls = npm.calls();
    success(&bounded(&mut repair));
    old_calls.sort();
    let new_call = npm
        .calls()
        .into_iter()
        .find(|pid| old_calls.binary_search(pid).is_err())
        .expect("install should call fake npm on repair");
    let env_bytes = fs::read(npm.log.join(format!("env.{new_call}"))).unwrap();
    let env = pairs(&env_bytes);
    for key in PROXY_KEYS {
        assert_eq!(env[key], inherited(key));
    }
    assert!(!env.contains_key("NPM_TOKEN"));
    assert_eq!(npm.calls().len(), modes.len() + 2);
    assert!(f.tools.join(SELECTED_PI).is_file());
    assert_eq!(snapshot(&f.bin), launcher);
    assert_inherited(&bounded(&mut launch(&f, &f.sandbox.0)));
    assert_eq!(snapshot(&root), before);
}

#[test]
fn parallel_profiles_share_one_installation_and_recheck_under_lock() {
    let f = fixture();
    let npm = Installer::new(&f);
    npm.mode("hold");
    success(&call(&f, &["init", OTHER, "--host", "pi", "--no-input"]));
    let mut first = Job::start(&mut npm.apply(PROFILE));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !npm.log.join("held").exists() {
        if first.child.try_wait().unwrap().is_some() {
            panic!(
                "apply exited before reaching fake npm: {:?}",
                first.finish()
            );
        }
        assert!(Instant::now() < deadline, "fake npm was never reached");
        thread::sleep(Duration::from_millis(20));
    }
    let mut second = Job::start(&mut npm.apply(OTHER));
    second.wait_for_lock(current(&f).parent().unwrap(), Some("WRITE"));
    assert_eq!(
        npm.calls().len(),
        1,
        "second npm ran during the first install"
    );
    assert!(second.child.try_wait().unwrap().is_none());
    write(&npm.log.join("release"), "");
    success(&first.finish());
    success(&second.finish());
    assert_eq!(npm.calls().len(), 1);
    assert!(f.tools.join(SELECTED_PI).is_file());
    for profile in [PROFILE, OTHER] {
        let output = bounded(&mut isolated(&f, f.bin.join(profile)));
        success(&output);
        assert_eq!(pairs(&output.stdout)["PRYCE_PROFILE"], profile);
    }
}

#[test]
fn install_rereads_paths_and_project_under_profile_lock() {
    for change_paths in [false, true] {
        let f = fixture();
        let npm = Installer::new(&f);
        let (checkout, project_local) = project(&f);
        let profile_dir = f.data.join("profiles").join(PROFILE);
        fs::create_dir_all(&profile_dir).unwrap();
        let guard = fs::File::open(&profile_dir).unwrap();
        guard.lock_shared().unwrap();
        write(&project_local, "[profiles.pi-work]\nproxy = 'off'\n");
        let apply = || {
            let mut command = npm.apply(PROFILE);
            command.arg("--project").arg(&checkout);
            command
        };
        let preview = bounded(apply().arg("--dry-run"));
        success(&preview);
        assert!(String::from_utf8_lossy(&preview.stdout).contains("Would install Pi"));
        let mut job = Job::start(&mut apply());
        // An exclusive waiter has completed the earlier shared-lock preflight.
        job.wait_for_lock(&profile_dir, Some("WRITE"));
        let expected = if change_paths {
            f.configured(&format!(
                "data_dir = {:?}\ntools_dir = {:?}\nbin_dir = {:?}\n",
                f.data,
                f.data.join("compiled/new-tool"),
                f.bin
            ));
            &["paths changed during apply"][..]
        } else {
            write(&project_local, "[profiles.pi-work]\nproxy = 'inherit'\n");
            &["invalid proxy selection", "L6"][..]
        };
        let before = snapshot(&f.sandbox.0);
        drop(guard);
        assert_rejected_for(&job.finish(), expected);
        assert_eq!(snapshot(&f.sandbox.0), before);
        assert!(npm.calls().is_empty());
        assert_no_publication(&f);
    }
}

#[test]
fn install_rechecks_occupied_current_under_tool_lock() {
    let f = fixture();
    let npm = Installer::new(&f);
    let current = current(&f);
    let tool = current.parent().unwrap();
    fs::create_dir_all(tool).unwrap();
    let guard = fs::File::open(tool).unwrap();
    guard.lock().unwrap();
    let mut job = Job::start(&mut npm.apply(PROFILE));
    job.wait_for_lock(tool, Some("WRITE"));
    symlink("user-missing", &current).unwrap();
    let before = snapshot(&f.sandbox.0);
    drop(guard);
    assert_rejected_for(&job.finish(), &["current", "occupied", "--install"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
    assert!(npm.calls().is_empty());
    assert_no_publication(&f);
}

fn path_settings(f: &Fixture) -> String {
    format!(
        "data_dir = {:?}\ntools_dir = {:?}\nbin_dir = {:?}\n",
        f.data, f.tools, f.bin
    )
}

fn configure_paths(f: &Fixture) {
    f.configured(&path_settings(f));
}

fn assert_install_path_conflict(
    f: &Fixture,
    profile: &str,
    project: Option<&Path>,
    conflict: &Path,
    setting: &str,
) -> Result<(), String> {
    success(&call(f, &["init", profile, "--host", "pi", "--no-input"]));
    let npm = Installer::new(f);
    let probe = Probe::new();
    let url = probe.url("http");
    let helper = f.sandbox.join("fixture helper");
    let marker = f.sandbox.join("helper-ran");
    executable(&helper, "#!/bin/sh\n: > \"$1\"\nexit 91\n");
    f.configured(&format!(
        "{}[common]\nproxy = 'route'\n{}resolve_cmd = [{helper:?}, {marker:?}]\n",
        path_settings(f),
        proxy_def("route", &url)
    ));
    let before = snapshot(&f.sandbox.0);
    let apply = || {
        let mut command = npm.apply(profile);
        if let Some(project) = project {
            command.arg("--project").arg(project);
        }
        command
    };
    let preview = bounded(apply().arg("--dry-run"));
    assert_eq!(snapshot(&f.sandbox.0), before, "preview at {conflict:?}");
    let actual = bounded(&mut apply());
    let calls = npm.calls().len();
    let unchanged = snapshot(&f.sandbox.0) == before;
    let probed = match probe.0.accept() {
        Ok(_) => true,
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => false,
        Err(error) => panic!("loopback probe: {error}"),
    };
    let helper_ran = marker.exists();
    if preview.status.success()
        || actual.status.success()
        || calls != 0
        || !unchanged
        || probed
        || helper_ran
    {
        let report = |output: &Output| {
            format!(
                "{} ({})",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )
        };
        return Err(format!(
            "{conflict:?}: preview {}, actual {}, fake npm calls {calls}, snapshot unchanged {unchanged}, probed {probed}, helper ran {helper_ran}",
            report(&preview),
            report(&actual),
        ));
    }
    for output in [&preview, &actual] {
        failure(output);
        no_echo(output, &[&url]);
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        let lower = diagnostic.to_ascii_lowercase();
        assert!(
            lower.contains("path") && (lower.contains("conflict") || lower.contains("overlap")),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains(setting) && diagnostic.contains(&*conflict.to_string_lossy()),
            "{diagnostic}"
        );
    }
    absent(&marker);
    for path in [
        current(f),
        f.bin.join(profile),
        f.bin.join(format!(".{profile}.pryce.json")),
        f.data
            .join(format!("compiled/profiles/{profile}/launch.json")),
        f.data.join(format!("profiles/{profile}/owner.json")),
    ] {
        absent(&path);
    }
    Ok(())
}

#[test]
fn r2_install_rejects_profile_lock_as_tool_directory() {
    let mut f = fixture();
    f.tools = f.data.join("profiles");
    fs::create_dir_all(f.tools.join("pi")).unwrap();
    assert_install_path_conflict(&f, "pi", None, &f.tools.join("pi"), "tools_dir").unwrap();
}

#[test]
fn r2_install_rejects_current_as_launcher() {
    let mut f = fixture();
    f.bin = f.tools.join("pi");
    assert_install_path_conflict(&f, "current", None, &current(&f), "bin_dir").unwrap();
}

#[test]
fn install_rejects_tool_directory_as_launcher() {
    let mut f = fixture();
    f.bin = f.tools.clone();
    assert_install_path_conflict(&f, "pi", None, &f.tools.join("pi"), "bin_dir").unwrap();
}

fn neighboring_native_state(f: &Fixture) {
    let root = native_state(&f.data);
    fs::rename(&root, root.with_file_name(OTHER)).unwrap();
}

#[test]
fn install_rejects_shallow_and_nested_managed_paths() {
    let mut rejected = Vec::new();
    for tree in ["roots", "compiled", "profiles"] {
        for relative in [PathBuf::from(tree), Path::new(tree).join("other/deep")] {
            let mut f = fixture();
            neighboring_native_state(&f);
            f.tools = f.data.join(relative);
            rejected.extend(
                assert_install_path_conflict(&f, PROFILE, None, &f.tools.join("pi"), "tools_dir")
                    .err(),
            );
        }
    }
    assert!(rejected.is_empty(), "{}", rejected.join("\n"));
}

#[test]
fn install_rejects_output_slots_and_their_descendants() {
    let mut rejected = Vec::new();
    for slot in [OWNER, SPEC, "overlay"] {
        for suffix in ["", "child"] {
            let mut f = fixture();
            neighboring_native_state(&f);
            let (checkout, local) = project(&f);
            let id = local.file_stem().unwrap().to_str().unwrap();
            let overlay = format!("compiled/projects/{id}/{PROFILE}/overlay.json");
            let relative = if slot == "overlay" { &overlay } else { slot };
            f.tools = f.data.join(relative).join(suffix);
            rejected.extend(
                assert_install_path_conflict(
                    &f,
                    PROFILE,
                    Some(&checkout),
                    &f.tools.join("pi"),
                    "tools_dir",
                )
                .err(),
            );
        }
    }
    assert!(rejected.is_empty(), "{}", rejected.join("\n"));
}

#[test]
fn r2_install_accepts_legal_nesting_and_keeps_existing_pi() {
    let mut f = fixture();
    f.data = f.sandbox.0.clone();
    f.tools = f.sandbox.join("shared/custom tools");
    f.bin = f.tools.join("pi");
    configure_paths(&f);
    let npm = Installer::new(&f);
    let before = snapshot(&f.sandbox.0);
    success(&bounded(npm.apply(PROFILE).arg("--dry-run")));
    assert!(npm.calls().is_empty());
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&npm.install());
    assert_eq!(npm.calls().len(), 1);
    assert_inherited(&bounded(&mut launch(&f, &f.sandbox.0)));
    let installed = snapshot(&current(&f));
    let before = snapshot(&f.sandbox.0);
    success(&bounded(npm.apply(PROFILE).arg("--dry-run")));
    success(&npm.install());
    assert_eq!(npm.calls().len(), 1);
    assert_eq!(snapshot(&f.sandbox.0), before);
    success(&call(&f, &["clean", PROFILE]));
    assert_eq!(snapshot(&current(&f)), installed);

    f.tools = f.data.join("profiles");
    configure_paths(&f);
    install_probe_pi(&f);
    success(&call(&f, &["init", "pi", "--host", "pi", "--no-input"]));
    let npm = Installer::new(&f);
    success(&bounded(npm.apply("pi").arg("--dry-run")));
    success(&bounded(&mut npm.apply("pi")));
    assert_eq!(npm.calls().len(), 1);
    let output = bounded(&mut isolated(&f, f.bin.join("pi")));
    success(&output);
    assert_eq!(pairs(&output.stdout)["PRYCE_PROFILE"], "pi");
}

#[test]
fn r2_install_does_not_replace_unavailable_global_policy_with_l4() {
    let f = fixture();
    let npm = Installer::new(&f);
    let live = Probe::new();
    let live_url = live.url("http");
    let (_reserved, down) = closed_url();
    write(&f.config.join(LOCAL_PROFILE), proxy_def("route", &live_url));
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'route'\n{}",
        proxy_def("route", &down)
    ));
    let blocked = bounded(npm.apply(PROFILE).env("PRYCE_PROXY", "off"));
    assert_rejected_for(&blocked, &["unreachable"]);
    no_echo(&blocked, &[&down, &live_url]);

    f.configured(&format!("{LOCAL_TOML}[common]\nproxy = 'route'\n"));
    let before = snapshot(&f.sandbox.0);
    let preview = bounded(npm.apply(PROFILE).arg("--dry-run"));
    assert_rejected_for(&preview, &["Global", "install policy"]);
    assert_eq!(snapshot(&f.sandbox.0), before);
    let actual = npm.install();
    assert_rejected_for(&actual, &["Global", "install policy"]);
    no_echo(&actual, &[&live_url]);
    live.untouched();
    assert!(npm.calls().is_empty());
    absent(&current(&f));
    assert_no_publication(&f);
}

#[test]
fn r2_install_refuses_direct_after_final_proxy_probe_exhausts_budget() {
    let f = fixture();
    let npm = Installer::new(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    local_proxy(&f, &slow_candidates(&url, 10));
    let output = npm.install();
    assert!(
        npm.calls().is_empty(),
        "fake npm ran after budget exhaustion: {output:?}"
    );
    assert_no_publication(&f);
    assert_budget(&output, &url);
}

#[test]
fn json_install_proxy_runtime_failure_points_to_global_proxy_not_npm() {
    let check = |f: &Fixture, npm: &Installer, secret_url: &str| {
        let output = bounded(npm.apply(PROFILE).arg("--json"));
        assert!(
            npm.calls().is_empty(),
            "npm ran on proxy failure: {output:?}"
        );
        assert_no_publication(f);
        no_echo(&output, &[secret_url]);
        let report = json_report(&output, "apply", 1, false);
        assert_eq!(report["profiles"][0]["installation"], "failed", "{report}");
        let issue = report["issues"]
            .as_array()
            .unwrap()
            .iter()
            .find(|issue| issue["code"] == "installation_failed" && issue["severity"] == "error")
            .unwrap_or_else(|| panic!("missing installation_failed: {report}"));
        let remedy = issue["remedy"].as_str().unwrap().to_ascii_lowercase();
        assert!(
            remedy.contains("proxy")
                && (remedy.contains("global") || remedy.contains("l1/l2"))
                && !remedy.contains("npm on path"),
            "{report}"
        );
    };

    let f = fixture();
    let npm = Installer::new(&f);
    let (_reserved, down) = closed_url();
    f.configured(&format!(
        "{LOCAL_TOML}[common]\nproxy = 'route'\n{}",
        proxy_def("route", &down)
    ));
    check(&f, &npm, &down);

    let f = fixture();
    let npm = Installer::new(&f);
    let slow = SlowProbe::new();
    let url = slow.url();
    local_proxy(&f, &slow_candidates(&url, 10));
    check(&f, &npm, &url);
}
