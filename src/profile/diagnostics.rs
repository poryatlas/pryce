use super::*;
use resolve::Mode;

const SKIPPED: &str = "not_checked";

fn scan(path: &Path, suffix: &str, mut add: impl FnMut(String)) -> Checked<()> {
    let Some(dir) = open_dir(path, false, ScanFailed, "cannot open Profile directory")? else {
        return Ok(());
    };
    let message = "cannot scan Profile directory";
    for entry in std::fs::read_dir(dir.entry(".")).io_err(ScanFailed, message)? {
        let name = entry.io_err(ScanFailed, message)?.file_name();
        if let Some(name) = name
            .to_str()
            .and_then(|name| name.strip_suffix(suffix))
            .filter(|name| valid_name(name))
        {
            add(name.into());
        }
    }
    Ok(())
}

fn list(config: &Path, report: &mut Report) -> Checked<()> {
    let mut names = BTreeMap::new();
    let config_scan = scan(&config.join("profiles"), ".toml", |name| {
        names.insert(name, true);
    });
    let data_scan = config::clean_data(config).and_then(|data| {
        scan(&data.join("profiles"), "", |name| {
            names.entry(name).or_insert(false);
        })
    });
    let mut errors: Vec<_> = [config_scan, data_scan]
        .into_iter()
        .filter_map(std::result::Result::err)
        .map(|failure| failure.detail)
        .collect();
    for (name, has_source) in names {
        if let Err(failure) = show(config, &name, None, Some(has_source), report)
            && failure.reason != Reported
        {
            errors.push(format!("{name}: {}", failure.detail));
        }
        report.end_profile();
    }
    if report.has_profiles() {
        report.heading("PROFILE  HOST  CONFIG  APPLIED  PI");
    } else if errors.is_empty() {
        report.heading("No Profiles found.");
    }
    for error in &errors {
        report.problem(ScanFailed, error);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Failure::reported())
    }
}

fn path_status(spec: &Spec, report: &mut Report) -> &'static str {
    let (status, code, detail) = match invoked_entry(Path::new(&spec.profile)) {
        Ok(path) if path == spec.launcher => return "ready",
        Ok(path) => (
            "shadowed",
            "path_shadowed",
            format!("PATH shadows the managed launcher with {path:?}."),
        ),
        Err(_) => (
            "missing",
            "path_missing",
            "Launcher is unavailable by name on PATH.".into(),
        ),
    };
    let remedy = format!(
        "Invoke {} directly or put its directory first on PATH.",
        shell_quote(&spec.launcher)
    );
    report.issue(code, "warning", &remedy, &format!("{detail} {remedy}"));
    status
}

fn check_project(
    config: &Path,
    name: &str,
    path: &Path,
    plan: Option<&Plan>,
    actual: Option<&Spec>,
    sources: &mut resolve::Sources,
    report: &mut Report,
) -> Checked<(&'static str, Option<String>)> {
    let root = project::canonical(path, false).reason(ProjectInvalidPath)?;
    let id = project::id(&root);
    report.line(format_args!("Project ID: {id}\nProject root: {root:?}"));
    report.set("project_id", &id);
    report.set("project_root", &root);
    let Some(plan) = plan else {
        return Ok((SKIPPED, None));
    };
    let (mut overlay, notes) = resolve::overlay_sources(config, name, &root, &id, plan)?;
    sources.extend(notes);
    let Some(spec) = actual else {
        return Ok((SKIPPED, overlay.proxy));
    };
    let matched = project::nearest(&spec.projects, &root).map(|(_, entry)| &entry.root);
    report.set("matched_project_root", matched);
    report.line(format_args!(
        "Matched project root: {}",
        matched.map_or_else(|| "none".into(), |path| format!("{path:?}"))
    ));
    if let Err(failure) = spec.check_project_id(&id, &root) {
        report.failure(&failure);
        return Ok(("unknown", overlay.proxy));
    }
    let (status, output, issue) = spec.overlay_state(&id, &mut overlay)?;
    if let Some(failure) = issue {
        report.set("project_paths", [&output.path]);
        report.failure(&failure);
    }
    Ok((status, overlay.proxy))
}

fn show(
    config: &Path,
    name: &str,
    project: Option<&Path>,
    listing: Option<bool>,
    report: &mut Report,
) -> Checked<()> {
    let listed = listing.is_some();
    let (candidate, layers) = match current_exe().and_then(|exe| Spec::load(config, name, exe)) {
        Ok((spec, layers, explicit)) => (Some((spec, explicit)), Ok(layers)),
        Err(error) => (
            config::diagnostic_paths(config)
                .and_then(|paths| Spec::from_paths(config, name, current_exe()?, paths))
                .ok(),
            Err(error),
        ),
    };
    let candidate = candidate.as_ref().map(|(spec, explicit)| (spec, *explicit));
    let data = candidate.map_or_else(
        || config::clean_data(config),
        |(spec, _)| Ok(spec.data_dir.clone()),
    );
    let mut _guard = None;
    let recorded = data.as_ref().map_err(Clone::clone).and_then(|data| {
        _guard = lock(data, name, false, false)?;
        let expected_config = (listing != Some(false)).then_some(config);
        _guard
            .as_ref()
            .map(|dir| Owner::read(dir, data, name, expected_config))
            .transpose()
            .map(Option::flatten)
    });
    if let Some(has_source) = listing {
        if !has_source
            && !matches!(recorded.as_ref().map_err(Clone::clone)?, Some(owner) if owner.config_dir == config && owner.state != State::Idle)
        {
            return Ok(());
        }
        report.profile(name);
    }
    let previous = recorded.as_ref().ok().and_then(Option::as_ref);
    let spec = candidate
        .map(|(spec, _)| spec)
        .or_else(|| previous.map(|owner| &owner.expected));
    let mut moved = false;
    let inspected = recorded.as_ref().map_err(Clone::clone).and_then(|_| match spec {
        Some(spec) => {
            if let Some(owner) = previous
                && owner.state == State::Published
                && !owner.expected.same_paths(spec)
            {
                moved = inspect(&owner.expected, previous)?;
            }
            inspect(spec, previous)
        }
        None => {
            let data = data.as_ref().unwrap();
            let launch = spec_path(data, name);
            let orphan = open_dir(
                parent(&launch),
                false,
                OutputPathUnreadable,
                "cannot inspect launch spec directory",
            )?
            .map(|dir| fs::optional(std::fs::symlink_metadata(entry(&dir, &launch))))
            .transpose()
            .io_err(OutputPathUnreadable, "cannot inspect launch spec")?
            .flatten()
            .is_some();
            if orphan || root_identity(&data.join("roots").join(name))?.is_some() {
                return Ownership.fail("Profile outputs exist without a matching ownership record. Check the original data directory.");
            }
            Ok(false)
        }
    });
    let owned = data.is_ok()
        && recorded.is_ok()
        && !matches!(&inspected, Err(failure) if failure.reason == Ownership);
    let mut recovery = if !listed && owned {
        match previous {
            None => "none",
            Some(owner) if owner.state == State::Idle => "none",
            Some(owner) if owner.state == State::Publishing => {
                owner.check_interrupted().unwrap_or_else(|failure| {
                    report.failure(&failure);
                    "unknown"
                })
            }
            Some(owner) if owner.backup.is_none() => "none",
            Some(owner) => {
                if inspected.is_err()
                    && let Err(failure) = owner.check_backup_target()
                {
                    report.failure(&failure);
                }
                "unknown"
            }
        }
    } else {
        SKIPPED
    };
    if let Err(failure) = &inspected {
        let prefix = spec
            .filter(|_| previous.is_some())
            .map(Spec::command_prefix);
        let v2_tx =
            failure.reason == PublicationIncomplete && previous.is_some_and(Owner::v2_non_clean_tx);
        let stripped = failure
            .detail
            .strip_suffix(RECOVER)
            .or_else(|| failure.detail.strip_suffix(RECOVER_OWNER))
            .unwrap_or(&failure.detail)
            .trim_end();
        let (code, detail, remedy) = match (data.is_err(), v2_tx, recovery) {
            (true, _, _) => (
                PublicationUnchecked.code(),
                stripped,
                PublicationUnchecked.remedy().to_owned(),
            ),
            (false, true, "unknown") => (
                PublicationIncomplete.code(),
                "Profile publication is incomplete, and the recorded transaction snapshot is missing or conflicts with its ownership record.",
                RecoveryEvidence.remedy().to_owned(),
            ),
            (false, true, SKIPPED) => (
                PublicationIncomplete.code(),
                "Profile publication is incomplete.",
                format!(
                    "Preserve state and run 'pryce show {name}' to inspect the interrupted operation."
                ),
            ),
            _ => {
                let remedy = match (failure.reason, recovery, prefix) {
                    (PublicationIncomplete, "interrupted", Some(prefix)) => {
                        format!("Run {prefix} apply {name} --restore --dry-run.")
                    }
                    (PublicationIncomplete, "cleaning", _) => format!(
                        "Retry the original clean command for {name} with the same config, data and project arguments."
                    ),
                    (PublicationMoved, _, Some(prefix)) => format!(
                        "Run {prefix} clean {name} using the original Profile registration, then apply with the new paths."
                    ),
                    (PublicationDamaged | PublicationIncomplete, _, Some(prefix)) => format!(
                        "Preserve or move aside any conflicting output, then run {prefix} clean {name} before applying again."
                    ),
                    _ => failure.reason.remedy().replace("<profile>", name),
                };
                (failure.reason.code(), stripped, remedy)
            }
        };
        report.fault(code, &remedy, &format!("{detail}\n{remedy}"));
    }

    let mut sources = resolve::Sources::default();
    let (mut config_status, source) = if recorded.is_ok() || data.is_err() {
        let plan = layers
            .and_then(|layers| resolve::source(layers).reason(ConfigInvalid))
            .and_then(|(plan, notes)| {
                sources.extend(notes);
                let files = assets::read_sources(config, &plan.assets)?;
                if !files.is_empty()
                    && let Some((spec, _)) = candidate
                {
                    spec.check_asset_dir(&spec.asset_dir(&fs::token()), true)?;
                }
                Ok((plan, files))
            });
        match plan {
            Ok(plan) => ("valid", Some(plan)),
            Err(failure) => {
                report.failure(&failure);
                (
                    if failure.reason == ConfigUnreadable {
                        "unknown"
                    } else {
                        "invalid"
                    },
                    None,
                )
            }
        }
    } else {
        ("unknown", None)
    };
    let mut applied = match inspected {
        Ok(false) => "missing",
        Err(_) if moved => "outdated",
        _ => "unknown",
    };
    let (mut project_status, project_proxy) = if let Some(path) = project.filter(|_| owned) {
        let actual = inspected
            .is_ok()
            .then(|| previous.map(|owner| &owner.expected).or(spec))
            .flatten();
        match check_project(
            config,
            name,
            path,
            source.as_ref().map(|(plan, _)| plan),
            actual,
            &mut sources,
            report,
        ) {
            Ok(result) => result,
            Err(failure) => {
                if config_status == "valid" {
                    config_status =
                        if matches!(failure.reason, ProjectUnreadable | ProjectInvalidPath) {
                            "unknown"
                        } else {
                            "invalid"
                        };
                }
                report.failure(&failure);
                ("unknown", None)
            }
        }
    } else {
        (SKIPPED, None)
    };

    let mut binary = "unknown";
    let mut credentials = SKIPPED;
    let mut proxy_status = SKIPPED;
    let mut path_state = SKIPPED;
    if let Some(spec) = spec {
        let explicit = candidate.map_or_else(
            || spec.executable != spec.tools_dir.join("pi/current/bin/pi"),
            |(_, explicit)| explicit,
        );
        binary = match tools::check_pi(&spec.executable, explicit) {
            Ok(()) => "ready",
            Err(failure) => {
                report.failure(&failure);
                "unavailable"
            }
        };
        if !listed {
            let locator = spec.locator_path();
            let launch = spec.spec_path();
            let rows = [
                ("config_dir", "Config directory", &spec.config_dir),
                ("data_dir", "Data directory", &spec.data_dir),
                ("tools_dir", "Tools directory", &spec.tools_dir),
                ("bin_dir", "Bin directory", &spec.bin_dir),
                ("pi_executable", "Pi executable", &spec.executable),
                ("native_root", "Native root", &spec.root),
                ("launcher", "Launcher", &spec.launcher),
                ("locator", "Locator", &locator),
                ("launch_spec", "Launch spec", &launch),
            ];
            report.set(
                "paths",
                rows.iter()
                    .map(|(key, _, path)| (*key, *path))
                    .collect::<BTreeMap<_, _>>(),
            );
            for (_, label, path) in rows {
                report.line(format_args!("{label}: {path:?}"));
            }
            if binary == "ready" && spec.executable.to_str().is_some() {
                let command = format!("{} --version", shell_quote(&spec.executable));
                report.line(format_args!("Check Pi version: {command}"));
                report.set("pi_version_command", command);
            }
            if inspected == Ok(true) {
                path_state = path_status(spec, report);
            }
        }
        let published = previous.filter(|_| inspected == Ok(true));
        let mut blocked = false;
        if let Some(owner) = published
            && !listed
            && project_status != "unknown"
        {
            if let Err(failure) = owner.check_registered_overlays(None, Some(report)) {
                blocked = true;
                if owner.backup.is_some() {
                    recovery = "unknown";
                }
                report.failure(&failure);
            } else if owner.backup.is_some() {
                match owner.preflight_undo(true) {
                    Ok(Some(_)) => recovery = "available",
                    Ok(None) => recovery = "none",
                    Err(failure) => {
                        recovery = "unknown";
                        blocked = failure.reason != RecoveryEvidence;
                        let failure = if failure.reason.code() == "native_conflict"
                            || failure.reason == NativeCapacity
                        {
                            failure.with_detail(|detail| owner.expected.native_error(detail))
                        } else {
                            failure
                        };
                        report.failure(&failure);
                    }
                }
            } else if owner.pending_cleanup()
                && let Err(failure) = owner.clone().check_cleanup(None)
            {
                blocked = true;
                report.failure(&failure);
            }
        }
        if !listed
            && project_status != "unknown"
            && !blocked
            && let Some(owner) = previous.filter(|_| inspected.is_ok())
            && matches!(owner.state, State::Published | State::Idle)
            && let Err(failure) = owner.check_native()
        {
            blocked = true;
            report.failure(&failure);
        }
        if config_status == "valid"
            && inspected.is_ok()
            && let Some((mut plan, files)) = source
        {
            if project_status != "unknown" && !listed && !blocked {
                (credentials, proxy_status) = readiness(
                    spec,
                    &mut plan,
                    previous,
                    binary,
                    project_proxy.as_deref(),
                    report,
                );
            }
            if let Some(owner) = published
                && project_status != "unknown"
                && (listed || credentials != SKIPPED)
            {
                let expected = &owner.expected.plan;
                plan.owners.clone_from(&expected.owners);
                let ok_assets = owner
                    .assets
                    .last()
                    .map_or(files.is_empty(), |last| last.matches(&files));
                applied = if ok_assets && plan == *expected {
                    "current"
                } else {
                    "outdated"
                };
                if ok_assets && applied == "outdated" && (listed || credentials == "unknown") {
                    let required = plan
                        .model
                        .as_deref()
                        .and_then(|alias| plan.route(alias).ok());
                    let optional: Vec<_> = plan
                        .accounts
                        .iter()
                        .filter(|(name, account)| {
                            (account.mode == Mode::Secret || listed && account.mode == Mode::Env)
                                && !expected.accounts.contains_key(*name)
                                && required.is_none_or(|(model, _)| model.account != **name)
                        })
                        .map(|(name, _)| name.clone())
                        .collect();
                    resolve::omit_accounts(&mut plan, &optional);
                    if plan == *expected {
                        applied = "unknown";
                    }
                }
            }
            if project_status == "current" && applied == "outdated" {
                project_status = "outdated";
            }
        }
        if config_status == "valid" && applied == "outdated" && !moved {
            let remedy = format!("Run {} apply {name}.", spec.command_prefix());
            report.issue(
                "publication_outdated",
                "warning",
                &remedy,
                &format!("Configuration changed since last apply. {remedy}"),
            );
        }
        if inspected == Ok(true) && previous.is_some_and(Owner::pending_cleanup) {
            if !listed {
                report.line("Cleanup: pending");
            }
            report.set("cleanup", "pending");
        }
    }
    if listed {
        report.line(format_args!(
            "{name}  pi  {config_status}  {applied}  {binary}"
        ));
    } else {
        report.heading(format_args!(
            "Profile: {name}\nHost: pi\nConfig: {config_status}\nApplied: {applied}\nPi: {binary}\nCredentials: {credentials}\nRecovery: {recovery}\nPATH: {path_state}\nPryce version: {}",
            env!("CARGO_PKG_VERSION")
        ));
        if project.is_some() && owned {
            report.line(format_args!("Project overlay: {project_status}"));
        }
        report.line(&sources);
        report.set("sources", sources);
    }
    for (key, value) in [
        ("host", "pi"),
        ("config", config_status),
        ("applied", applied),
        ("binary", binary),
        ("credentials", credentials),
        ("recovery", recovery),
        ("path", path_state),
        ("project", project_status),
        ("proxy", proxy_status),
    ] {
        report.set(key, value);
    }
    if !listed && report.failed() {
        Err(Failure::reported())
    } else {
        Ok(())
    }
}

fn readiness(
    spec: &Spec,
    plan: &mut Plan,
    previous: Option<&Owner>,
    binary: &str,
    project_proxy: Option<&str>,
    report: &mut Report,
) -> (&'static str, &'static str) {
    let default = plan
        .model
        .as_deref()
        .and_then(|alias| plan.route(alias).ok());
    let published = previous.filter(|owner| owner.state == State::Published);
    if default.is_none_or(|(_, account)| account.mode == Mode::Native)
        && binary == "ready"
        && previous.is_some_and(|owner| owner.root_id.is_some())
        && root_identity(&spec.root).ok().flatten() == previous.and_then(|owner| owner.root_id)
        && spec.root.to_str().is_some()
        && spec.executable.to_str().is_some()
    {
        let command = format!(
            "PI_CODING_AGENT_DIR={} {}",
            shell_quote(&spec.root),
            shell_quote(&spec.executable)
        );
        report.line(format_args!("Pi login: {command}\nEnter /login inside Pi."));
        report.set("login_command", command);
    }
    let remedy = "Restore the configured credential source for the reported account.";
    let (keys, unreadable) = match resolve::keys(&spec.config_dir, &plan.accounts, |_| true) {
        Ok(keys) => (keys, false),
        Err(e) => {
            report.fault("credential_unavailable", remedy, &e);
            let keys = resolve::keys(&spec.config_dir, &plan.accounts, |name| {
                plan.accounts[name].mode != Mode::Secret
            })
            .expect("without secret accounts, credential resolution only reads environment values");
            (keys, true)
        }
    };
    let mut credentials = if unreadable {
        "unknown"
    } else if plan
        .accounts
        .values()
        .all(|account| account.mode == Mode::Native)
    {
        "native"
    } else {
        "ready"
    };
    let mut uncertain = Vec::new();
    let omitted: Vec<_> = resolve::unavailable(plan, &keys)
        .into_iter()
        .filter(|name| {
            let required = default.is_some_and(|(model, _)| &model.account == name)
                || published.is_some_and(|owner| {
                    owner.expected.plan.accounts.get(name) == plan.accounts.get(name)
                });
            if unreadable && plan.accounts[name].mode == Mode::Secret {
                if !required {
                    uncertain.push(name.clone());
                }
                return false;
            }
            let (severity, message) = if required {
                if !unreadable {
                    credentials = "unavailable";
                }
                (
                    "error",
                    format!("Required or published account {name} has no credential."),
                )
            } else {
                (
                    "warning",
                    format!("Optional account {name} unavailable; its routes will be omitted."),
                )
            };
            report.issue(
                "credential_unavailable",
                severity,
                remedy,
                &format!("{message} {remedy}"),
            );
            !required
        })
        .collect();
    resolve::omit_accounts(plan, &omitted);
    let empty = Plan::default();
    let native = (|| -> Checked<()> {
        let before = previous
            .map(Owner::native_plan)
            .transpose()?
            .unwrap_or(&empty);
        let (plan, ()) = resolve_bindings(before, previous, |history| {
            let mut candidate = plan.clone();
            resolve::omit_accounts(&mut candidate, &uncertain);
            resolve::bind(&mut candidate, history)?;
            Ok((candidate, ()))
        })?;
        if published.is_some() {
            recovery::check_binding(before, &plan)?;
        }
        if unreadable || credentials == "unavailable" {
            return Ok(());
        }
        pi::check_auth(&spec.root, &plan)?;
        if published.is_some() && *before == plan {
            return Ok(());
        }
        pi::diff(&spec.root, before, &plan, published.is_none()).map(|_| ())
    })();
    let mut allow_proxy = true;
    if let Err(failure) = native {
        allow_proxy = failure.reason == NativeBinding;
        report.failure(&failure.with_detail(|detail| spec.native_error(detail)));
    }
    let choice = project_proxy.or(plan.proxy.as_deref());
    let status = if !allow_proxy {
        SKIPPED
    } else {
        match proxy::show(&plan.proxies, choice) {
            Ok((status, text)) => {
                if choice.is_some() || !plan.proxies.is_empty() {
                    report.line(format_args!("Proxy status: {text}"));
                }
                status
            }
            Err(e) => {
                report.problem(ProxyUnavailable, &e);
                "unavailable"
            }
        }
    };
    (credentials, status)
}

pub fn diagnose(command: Command, report: &mut Report) -> Checked<()> {
    let config = match config::config_dir(&command) {
        Ok(config) => config,
        Err(failure) => {
            if !command.name.is_empty() {
                report.line(format_args!(
                    "Profile: {}\nConfig: unknown\nApplied: unknown\nPi: unknown",
                    command.name
                ));
                for (key, value) in [
                    ("config", "unknown"),
                    ("applied", "unknown"),
                    ("binary", "unknown"),
                    ("recovery", SKIPPED),
                    ("credentials", SKIPPED),
                    ("proxy", SKIPPED),
                    ("path", SKIPPED),
                    ("project", SKIPPED),
                ] {
                    report.set(key, value);
                }
            }
            let code = if command.name.is_empty() {
                "scan_failed"
            } else {
                "config_unreadable"
            };
            report.issue(
                code,
                "error",
                "Set --config-dir to the intended configuration directory.",
                &failure.detail,
            );
            return Err(Failure::reported());
        }
    };
    if command.name.is_empty() {
        list(&config, report)
    } else {
        show(
            &config,
            &command.name,
            command.project.as_deref(),
            None,
            report,
        )
    }
}
