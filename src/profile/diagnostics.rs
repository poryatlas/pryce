use super::*;

const SKIPPED: &str = "not_checked";

fn scan(path: &Path, suffix: &str, mut add: impl FnMut(String)) -> Checked<()> {
    let Some(dir) = open_dir(path, false, "cannot open Profile directory")
        .map_err(|e| Reason::ScanFailed.err(e))?
    else {
        return Ok(());
    };
    let scan_error = |error| Reason::ScanFailed.io("cannot scan Profile directory", error);
    for entry in std::fs::read_dir(dir.entry(".")).map_err(scan_error)? {
        let name = entry.map_err(scan_error)?.file_name();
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
    let sources = scan(&config.join("profiles"), ".toml", |name| {
        names.insert(name, true);
    });
    let registrations = config::clean_data(config).and_then(|data| {
        scan(&data.join("profiles"), "", |name| {
            names.entry(name).or_insert(false);
        })
    });
    let mut errors: Vec<_> = [sources, registrations]
        .into_iter()
        .filter_map(std::result::Result::err)
        .map(|failure| failure.detail)
        .collect();
    for (name, has_source) in names {
        if let Err(failure) = show(config, &name, None, Some(has_source), report)
            && failure.reason != Reason::Reported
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
        report.problem(Reason::ScanFailed, error);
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
    let root =
        project::canonical(path, false).map_err(|error| Reason::ProjectInvalidPath.err(error))?;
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
    let matched = matched.map_or_else(|| "none".into(), |path| format!("{path:?}"));
    report.line(format_args!("Matched project root: {matched}"));
    let registered = spec.projects.get(&id);
    if registered.is_some_and(|entry| entry.root != root) {
        report.problem(
            Reason::ProjectIdCollision,
            "project ID collides with a different registered root",
        );
        return Ok(("unknown", overlay.proxy));
    }
    let output = spec.project_output(&id)?;
    overlay.generation.clone_from(&spec.generation);
    let status = match output.check_overlay() {
        Ok(true) => "missing",
        Ok(false) if registered.is_some_and(|entry| entry.overlay == overlay) => "current",
        Ok(false) => "outdated",
        Err(failure) => {
            report.set("project_paths", [&output.path]);
            report.failure(&failure);
            "unknown"
        }
    };
    Ok((status, overlay.proxy))
}

fn is_native_reason(reason: Reason) -> bool {
    reason.code() == "native_conflict" || reason == Reason::NativeCapacity
}

fn show(
    config: &Path,
    name: &str,
    project_path: Option<&Path>,
    listing: Option<bool>,
    report: &mut Report,
) -> Checked<()> {
    let listed = listing.is_some();
    let (candidate, layers) = match current_exe().and_then(|pryce| Spec::load(config, name, pryce))
    {
        Ok((spec, layers, explicit)) => (Some((spec, explicit)), Ok(layers)),
        Err(error) => (
            config::diagnostic_paths(config)
                .and_then(|paths| Spec::from_paths(config, name, current_exe()?, paths))
                .ok(),
            Err(error),
        ),
    };
    let candidate = candidate.as_ref().map(|(spec, explicit)| (spec, *explicit));
    let data = candidate
        .map(|(spec, _)| Ok(spec.data_dir.clone()))
        .unwrap_or_else(|| config::clean_data(config));
    let guard = data
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|data| lock(data, name, false, false));
    let recorded = guard.as_ref().map_err(Clone::clone).and_then(|dir| {
        if let Some(dir) = dir {
            Owner::read(
                dir,
                data.as_ref().expect("locked data directory"),
                name,
                if listing == Some(false) {
                    None
                } else {
                    Some(config)
                },
            )
        } else {
            Ok(None)
        }
    });
    if let Some(has_source) = listing {
        if !has_source {
            match recorded.as_ref().map_err(Clone::clone)? {
                Some(owner) if owner.config_dir == config && owner.state != State::Idle => {}
                _ => return Ok(()),
            }
        }
        report.profile(name);
    }
    let previous = recorded.as_ref().ok().and_then(Option::as_ref);
    let spec = candidate
        .map(|(spec, _)| spec)
        .or_else(|| previous.map(|owner| &owner.expected));
    let mut moved = false;
    let inspected = recorded.as_ref().map_err(Clone::clone).and_then(|_| {
        if let Some(spec) = spec {
            if let Some(owner) = previous
                && owner.state == State::Published
                && !owner.expected.same_paths(spec)
            {
                moved = inspect(&owner.expected, previous)?;
            }
            inspect(spec, previous)
        } else {
            let data = data.as_ref().expect("inspected data directory");
            let launch = spec_path(data, name);
            let orphan_launch = open_dir(parent(&launch), false, "cannot inspect launch spec directory")
                .map_err(|e| Reason::OutputPathUnreadable.err(e))?
                .map(|dir| fs::optional(std::fs::symlink_metadata(entry(&dir, &launch))))
                .transpose()
                .map_err(|e| Reason::OutputPathUnreadable.io("cannot inspect launch spec", e))?
                .flatten()
                .is_some();
            if orphan_launch || root_identity(&data.join("roots").join(name))?.is_some() {
                return Err(Reason::Ownership.err(
                    "Profile outputs exist without a matching ownership record. Check the original data directory.",
                ));
            }
            Ok(false)
        }
    });
    let owned = data.is_ok()
        && recorded.is_ok()
        && !matches!(&inspected, Err(failure) if failure.reason == Reason::Ownership);
    let mut recovery = SKIPPED;
    if !listed && owned {
        recovery = match previous {
            None => "none",
            Some(owner) if owner.state == State::Idle => "none",
            Some(owner) if owner.state == State::Publishing => match owner.check_interrupted() {
                Ok(status) => status,
                Err(failure) => {
                    report.failure(&failure);
                    "unknown"
                }
            },
            Some(owner) if owner.backup.is_none() => "none",
            Some(owner) if inspected.is_err() => match owner.check_backup_target() {
                Ok(()) => "unknown",
                Err(failure) => {
                    report.failure(&failure);
                    "unknown"
                }
            },
            Some(_) => "unknown",
        };
    }
    if let Err(failure) = &inspected {
        let command = spec
            .filter(|_| previous.is_some())
            .map(|spec| spec.command_prefix());
        let v2_incomplete = failure.reason == Reason::PublicationIncomplete
            && previous.is_some_and(Owner::v2_non_clean_tx);
        let detail = failure
            .detail
            .strip_suffix(RECOVER)
            .or_else(|| failure.detail.strip_suffix(RECOVER_OWNER))
            .unwrap_or(&failure.detail)
            .trim_end();
        let (code, detail, remedy) = if data.is_err() {
            (
                Reason::PublicationUnchecked.code(),
                detail,
                Reason::PublicationUnchecked.remedy().to_owned(),
            )
        } else if v2_incomplete && recovery == "unknown" {
            (
                Reason::PublicationIncomplete.code(),
                "Profile publication is incomplete, and the recorded transaction snapshot is missing or conflicts with its ownership record.",
                Reason::RecoveryEvidence.remedy().to_owned(),
            )
        } else if v2_incomplete && recovery == SKIPPED {
            (
                Reason::PublicationIncomplete.code(),
                "Profile publication is incomplete.",
                format!(
                    "Preserve state and run 'pryce show {name}' to inspect the interrupted operation."
                ),
            )
        } else {
            let remedy = match (failure.reason, recovery, command) {
                (Reason::PublicationIncomplete, "interrupted", Some(prefix)) => {
                    format!("Run {prefix} apply {name} --restore --dry-run.")
                }
                (Reason::PublicationIncomplete, "cleaning", _) => format!(
                    "Retry the original clean command for {name} with the same config, data and project arguments."
                ),
                (Reason::PublicationMoved, _, Some(prefix)) => format!(
                    "Run {prefix} clean {name} using the original Profile registration, then apply with the new paths."
                ),
                (Reason::PublicationDamaged | Reason::PublicationIncomplete, _, Some(prefix)) => {
                    format!(
                        "Preserve or move aside any conflicting output, then run {prefix} clean {name} before applying again."
                    )
                }
                _ => failure.reason.remedy().replace("<profile>", name),
            };
            (failure.reason.code(), detail, remedy)
        };
        report.fault(code, &remedy, &format!("{detail}\n{remedy}"));
    }

    let mut sources = resolve::Sources::default();
    let (mut config_status, source) = if recorded.is_ok() || data.is_err() {
        let plan = layers
            .and_then(|layers| {
                resolve::source(layers).map_err(|error| Reason::ConfigInvalid.err(error))
            })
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
                let status = if failure.reason == Reason::ConfigUnreadable {
                    "unknown"
                } else {
                    "invalid"
                };
                report.failure(&failure);
                (status, None)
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
    let (mut project_status, project_proxy) = if let Some(path) = project_path.filter(|_| owned) {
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
                    config_status = if matches!(
                        failure.reason,
                        Reason::ProjectUnreadable | Reason::ProjectInvalidPath
                    ) {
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
    let mut path = SKIPPED;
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
            let locator = spec.bin_dir.join(locator_name(name));
            let launch = spec.spec_path();
            let paths = BTreeMap::from([
                ("config_dir", &spec.config_dir),
                ("data_dir", &spec.data_dir),
                ("tools_dir", &spec.tools_dir),
                ("bin_dir", &spec.bin_dir),
                ("pi_executable", &spec.executable),
                ("native_root", &spec.root),
                ("launcher", &spec.launcher),
                ("locator", &locator),
                ("launch_spec", &launch),
            ]);
            report.set("paths", paths);
            report.line(format_args!(
                "Config directory: {:?}\nData directory: {:?}\nTools directory: {:?}\nBin directory: {:?}\nPi executable: {:?}\nNative root: {:?}\nLauncher: {:?}\nLocator: {locator:?}\nLaunch spec: {launch:?}",
                spec.config_dir, spec.data_dir, spec.tools_dir, spec.bin_dir,
                spec.executable, spec.root, spec.launcher,
            ));
            if binary == "ready" && spec.executable.to_str().is_some() {
                let command = format!("{} --version", shell_quote(&spec.executable));
                report.line(format_args!("Check Pi version: {command}"));
                report.set("pi_version_command", command);
            }
            if inspected == Ok(true) {
                path = path_status(spec, report);
            }
        }
        let published = previous.filter(|_| inspected == Ok(true));
        let mut readiness_blocked = false;
        if let Some(owner) = published
            && !listed
            && project_status != "unknown"
        {
            if let Err(failure) = recovery::check_registered_overlays(owner, None, Some(report)) {
                readiness_blocked = true;
                if owner.backup.is_some() {
                    recovery = "unknown";
                }
                report.failure(&failure);
            } else if owner.backup.is_some() {
                match recovery::preflight_undo(owner, true) {
                    Ok(Some(_)) => recovery = "available",
                    Ok(None) => recovery = "none",
                    Err(failure) => {
                        recovery = "unknown";
                        if failure.reason != Reason::RecoveryEvidence {
                            readiness_blocked = true;
                        }
                        let failure = if is_native_reason(failure.reason) {
                            failure.with_detail(|detail| owner.expected.native_error(detail))
                        } else {
                            failure
                        };
                        report.failure(&failure);
                    }
                }
            } else if recovery::pending_cleanup(owner)
                && let Err(failure) = recovery::check_cleanup(&mut owner.clone(), None)
            {
                readiness_blocked = true;
                report.failure(&failure);
            }
        }
        if !listed
            && project_status != "unknown"
            && !readiness_blocked
            && let Some(owner) = previous.filter(|_| inspected.is_ok())
            && matches!(owner.state, State::Published | State::Idle)
            && let Err(failure) = owner.native_plan().and_then(|live| {
                pi::compare_models(
                    &owner.expected.root,
                    live,
                    live,
                    owner.state != State::Published,
                )
                .map_err(|failure| {
                    failure.with_detail(|detail| owner.expected.native_error(detail))
                })
            })
        {
            readiness_blocked = true;
            report.failure(&failure);
        }
        if config_status == "valid"
            && inspected.is_ok()
            && let Some((mut plan, files)) = source
        {
            if project_status != "unknown" && !listed && !readiness_blocked {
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
                let assets_match = owner
                    .assets
                    .last()
                    .map_or(files.is_empty(), |last| last.matches(&files));
                applied = if assets_match && plan == *expected {
                    "current"
                } else {
                    "outdated"
                };
                if assets_match && applied == "outdated" && (listed || credentials == "unknown") {
                    let required = plan
                        .model
                        .as_deref()
                        .and_then(|alias| plan.route(alias).ok());
                    let optional = plan
                        .accounts
                        .iter()
                        .filter(|(name, account)| {
                            (account.mode == resolve::Mode::Secret
                                || listed && account.mode == resolve::Mode::Env)
                                && !expected.accounts.contains_key(*name)
                                && required.is_none_or(|(model, _)| model.account != **name)
                        })
                        .map(|(name, _)| name.clone())
                        .collect::<Vec<_>>();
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
        if inspected == Ok(true) && previous.is_some_and(recovery::pending_cleanup) {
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
            "Profile: {name}\nHost: pi\nConfig: {config_status}\nApplied: {applied}\nPi: {binary}\nCredentials: {credentials}\nRecovery: {recovery}\nPATH: {path}\nPryce version: {}",
            env!("CARGO_PKG_VERSION")
        ));
        if project_path.is_some() && owned {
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
        ("path", path),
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
    if default.is_none_or(|(_, account)| account.mode == resolve::Mode::Native)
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
        Err(error) => {
            report.fault("credential_unavailable", remedy, &error);
            let keys = resolve::keys(&spec.config_dir, &plan.accounts, |name| {
                plan.accounts[name].mode != resolve::Mode::Secret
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
        .all(|account| account.mode == resolve::Mode::Native)
    {
        "native"
    } else {
        "ready"
    };
    let mut uncertain = Vec::new();
    let omitted = resolve::unavailable(plan, &keys)
        .into_iter()
        .filter(|name| {
            let required = default.is_some_and(|(model, _)| &model.account == name)
                || published.is_some_and(|owner| {
                    owner.expected.plan.accounts.get(name) == plan.accounts.get(name)
                });
            if unreadable && plan.accounts[name].mode == resolve::Mode::Secret {
                if !required {
                    uncertain.push(name.clone());
                }
                return false;
            }
            let (severity, detail) = if required {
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
                &format!("{detail} {remedy}"),
            );
            !required
        })
        .collect::<Vec<_>>();
    resolve::omit_accounts(plan, &omitted);
    let empty = Plan::default();
    let native = (|| -> Checked<()> {
        let before = previous
            .map(Owner::native_plan)
            .transpose()?
            .unwrap_or(&empty);
        let (plan, ()) = resolve_bindings(before, previous, |history| {
            let mut plan = plan.clone();
            resolve::omit_accounts(&mut plan, &uncertain);
            resolve::bind(&mut plan, history)?;
            Ok((plan, ()))
        })?;
        if published.is_some() {
            recovery::check_binding(before, &plan)?;
        }
        if unreadable || credentials == "unavailable" {
            return Ok(());
        }
        if published.is_some() && *before == plan {
            return pi::check_auth(&spec.root, &plan);
        }
        pi::model_change(&spec.root, before, &plan, published.is_none()).map(|_| ())
    })();
    let mut allow_proxy = true;
    if let Err(failure) = native {
        allow_proxy = failure.reason == Reason::NativeBinding;
        report.failure(&failure.with_detail(|detail| spec.native_error(detail)));
    }
    let choice = project_proxy.or(plan.proxy.as_deref());
    let status = if allow_proxy {
        match proxy::show(&plan.proxies, choice) {
            Ok((status, text)) => {
                if choice.is_some() || !plan.proxies.is_empty() {
                    report.line(format_args!("Proxy status: {text}"));
                }
                status
            }
            Err(error) => {
                report.problem(Reason::ProxyUnavailable, &error);
                "unavailable"
            }
        }
    } else {
        SKIPPED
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
                for field in ["config", "applied", "binary"] {
                    report.set(field, "unknown");
                }
                for field in ["recovery", "credentials", "proxy", "path", "project"] {
                    report.set(field, SKIPPED);
                }
            }
            report.issue(
                if command.name.is_empty() {
                    "scan_failed"
                } else {
                    "config_unreadable"
                },
                "error",
                "Set --config-dir to the intended configuration directory.",
                &failure.detail,
            );
            return Err(Failure::reported());
        }
    };
    if command.name.is_empty() {
        return list(&config, report);
    }
    show(
        &config,
        &command.name,
        command.project.as_deref(),
        None,
        report,
    )
}
