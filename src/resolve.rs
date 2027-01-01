use crate::{
    Result, config, pi,
    project::Overlay,
    proxy::{self, Proxies},
    valid_name,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::Path,
};

pub type Catalog = BTreeMap<String, Model>;
pub type Accounts = BTreeMap<String, Account>;
pub type Environment = BTreeMap<String, String>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub account: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Account {
    pub provider: String,
    pub protocol: Option<Protocol>,
    pub base_url: Option<String>,
    pub mode: Mode,
    pub key_env: Option<String>,
    pub secret: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    OpenaiCompletions,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Native,
    Env,
    Secret,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub model: Option<String>,
    pub models: Vec<(String, Model)>,
    pub accounts: Accounts,
    pub owners: BTreeMap<String, (String, Account)>,
    pub env: BTreeMap<String, Option<String>>,
    #[serde(default, skip_serializing_if = "Proxies::is_empty")]
    pub proxies: Proxies,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
}

impl Plan {
    pub fn route(&self, alias: &str) -> Result<(&Model, &Account)> {
        self.models
            .iter()
            .find(|(name, _)| name == alias)
            .and_then(|(_, model)| Some((model, self.accounts.get(&model.account)?)))
            .ok_or_else(|| {
                "model is not enabled. Choose an enabled model and reapply the Profile.".into()
            })
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    model: Option<String>,
    models: Option<ModelList>,
    proxy: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ModelList {
    Replace(Vec<String>),
    Edit {
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
}

fn env_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
}

fn control(name: &str) -> bool {
    [
        "PRYCE_", "T3_", "PI_", "OMP_", "DSH_", "XDG_", "LD_", "DYLD_", "NODE_", "BUN_",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
        || ["PROXY", "TERM", "SSH_"]
            .iter()
            .any(|part| name.contains(part))
        || matches!(
            name,
            "PATH" | "HOME" | "SHELL" | "ENV" | "BASH_ENV" | "IFS" | "TMPDIR"
        )
}

fn env_setting(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    env_name(name)
        && !control(&upper)
        && ![
            "KEY",
            "TOKEN",
            "SECRET",
            "PASSWD",
            "PASSWORD",
            "CREDENTIAL",
            "AUTH",
            "ENDPOINT",
            "URL",
        ]
        .iter()
        .any(|part| upper.split('_').any(|word| word == *part))
}

fn endpoint(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    matches!(scheme, "http" | "https")
        && proxy::authority(authority, false)
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b))
}

fn validate_account(name: &str, account: &Account) -> Result<()> {
    let valid = match account.mode {
        Mode::Native => {
            let fields: Vec<_> = [
                ("protocol", account.protocol.is_some()),
                ("base_url", account.base_url.is_some()),
                ("key_env", account.key_env.is_some()),
                ("secret", account.secret.is_some()),
            ]
            .into_iter()
            .filter_map(|(field, present)| present.then_some(field))
            .collect();
            if !fields.is_empty() {
                return Err(format!(
                    "Remove {} from the native Pi account. Keep only provider and mode = \"native\", then sign in through Pi.",
                    fields.join(", ")
                ));
            }
            true
        }
        Mode::Env => {
            account.secret.is_none()
                && account
                    .key_env
                    .as_ref()
                    .is_some_and(|key| env_name(key) && !control(&key.to_ascii_uppercase()))
        }
        Mode::Secret => {
            account.key_env.is_none() && account.secret.as_deref().is_some_and(valid_name)
        }
    };
    if !valid_name(name) || !valid_name(&account.provider) || !valid {
        return Err("invalid account definition. Specify a provider and exactly the reference for its mode.".into());
    }
    if account.mode != Mode::Native
        && (account.protocol.is_none()
            || !account.base_url.as_deref().is_some_and(endpoint)
            || pi::builtin(&account.provider))
    {
        return Err("invalid explicit Pi account. Use a distinct custom provider ID, openai-completions and a plain HTTP(S) endpoint without credentials, query or fragment.".into());
    }
    Ok(())
}

pub fn install_policy((global, local, _, _): &config::Layers) -> Result<(Proxies, Option<String>)> {
    let choice = local
        .hosts
        .pi
        .proxy
        .as_ref()
        .or(local.common.proxy.as_ref())
        .or(global.hosts.pi.proxy.as_ref())
        .or(global.common.proxy.as_ref());
    proxy::validate(&local.proxies, choice.map(String::as_str))
        .map_err(|error| format!("Global L1/L2 install policy: {error}"))?;
    Ok((local.proxies.clone(), choice.cloned()))
}

fn check_proxy_choice(proxies: &Proxies, choice: &str, source: &str, inherit: bool) -> Result<()> {
    if choice == "off" || (inherit && choice == "inherit") || proxies.contains_key(choice) {
        Ok(())
    } else {
        Err(format!(
            "invalid proxy selection in {source}. Select a defined proxy or off."
        ))
    }
}

pub fn source((global, local, profile, private): config::Layers) -> Result<(Plan, String)> {
    let mut report = String::new();
    let mut catalog = BTreeMap::new();
    for (source, models) in [
        ("L1 config.toml", global.models),
        ("L2 config.local.toml", local.models),
        ("L3 Profile TOML", profile.models),
        ("L4 Profile local TOML", private.models),
    ] {
        for (alias, model) in models {
            if !valid_name(&alias)
                || !valid_name(&model.account)
                || model.id.trim() != model.id
                || model.id.is_empty()
                || model.id.starts_with('-')
                || model.id.contains("://")
                || model.id.chars().any(char::is_control)
            {
                return Err(format!(
                    "invalid model definition in {source}. Use a model ID and a named account."
                ));
            }
            catalog.insert(alias, (model, source));
        }
    }
    let mut bindings = BTreeMap::new();
    let mut environment = BTreeMap::new();
    for (source, accounts, env, unset) in [
        (
            "L2 config.local.toml",
            local.accounts,
            local.env,
            local.unset_env,
        ),
        (
            "L4 Profile local TOML",
            private.accounts,
            private.env,
            private.unset_env,
        ),
    ] {
        for (alias, account) in accounts {
            validate_account(&alias, &account).map_err(|error| format!("{source}: {error}"))?;
            bindings.insert(alias, (account, source));
        }
        if unset.iter().any(|key| env.contains_key(key)) {
            return Err(format!(
                "{source} sets and unsets the same environment variable."
            ));
        }
        for (key, value) in env
            .into_iter()
            .map(|(k, v)| (k, Some(v)))
            .chain(unset.into_iter().map(|k| (k, None)))
        {
            if !env_setting(&key)
                || value
                    .as_ref()
                    .is_some_and(|v| v.chars().any(char::is_control))
            {
                return Err(format!(
                    "invalid or reserved environment setting in {source}. Use non-secret process settings."
                ));
            }
            environment.insert(key, (value, source));
        }
    }

    if bindings.values().any(|(account, _)| {
        account
            .key_env
            .as_ref()
            .is_some_and(|key| environment.contains_key(key))
    }) {
        return Err(
            "environment settings cannot set or unset an explicit credential source.".into(),
        );
    }
    let mut plan = Plan {
        proxies: local.proxies,
        ..Plan::default()
    };
    proxy::validate(&plan.proxies, None)
        .map_err(|error| format!("L2 config.local.toml: {error}"))?;
    proxy::validate(&private.proxies, None)
        .map_err(|error| format!("L4 Profile local TOML: {error}"))?;
    plan.proxies.extend(private.proxies);
    for (key, (value, source)) in environment {
        writeln!(report, "Environment {key}: {source}").unwrap();
        plan.env.insert(key, value);
    }
    let mut default = None;
    let mut enabled = None::<Vec<String>>;
    let mut list_sources = Vec::new();
    let mut proxy_source = None;
    for (source, settings) in [
        ("L1 common", global.common),
        ("L1 hosts.pi", global.hosts.pi),
        ("L2 common", local.common),
        (
            "L2 hosts.pi",
            Settings {
                model: local.hosts.pi.model,
                models: local.hosts.pi.models,
                proxy: local.hosts.pi.proxy,
            },
        ),
        ("L3 settings", profile.settings),
        ("L4 settings", private.settings),
    ] {
        if let Some(choice) = settings.proxy {
            check_proxy_choice(&plan.proxies, &choice, source, true)?;
            plan.proxy = Some(choice);
            proxy_source = Some(source);
        }
        let known = |alias: &String| catalog.contains_key(alias);
        if let Some(alias) = settings.model {
            if !known(&alias) {
                return Err(format!(
                    "unknown default model in {source}. Select a defined alias."
                ));
            }
            default = Some((alias, source));
        }
        if let Some(list) = settings.models {
            match list {
                ModelList::Replace(models) if models.iter().all(known) => {
                    if models.iter().collect::<BTreeSet<_>>().len() != models.len() {
                        return Err(format!(
                            "duplicate model alias in {source}. List each alias once."
                        ));
                    }
                    enabled = Some(models);
                    list_sources.clear();
                }
                ModelList::Edit { add, remove } if add.iter().chain(&remove).all(known) => {
                    if add.iter().any(|alias| remove.contains(alias)) {
                        return Err(format!(
                            "model add/remove overlap in {source}. Use each alias in one operation."
                        ));
                    }
                    let models = enabled
                        .get_or_insert_with(|| default.iter().map(|(m, _)| m.clone()).collect());
                    models.retain(|alias| !remove.contains(alias));
                    for alias in add {
                        if !models.contains(&alias) {
                            models.push(alias);
                        }
                    }
                }
                _ => {
                    return Err(format!(
                        "unknown enabled model in {source}. Use defined aliases."
                    ));
                }
            }
            list_sources.push(source);
        }
    }
    if let Some((choice, source)) = plan.proxy.as_ref().zip(proxy_source) {
        writeln!(report, "Proxy {choice}: {source}").unwrap();
    }

    let Some((selected, source)) = default else {
        return Ok((plan, report));
    };
    writeln!(report, "Default model {selected}: {source}").unwrap();
    if !list_sources.is_empty() {
        writeln!(report, "Enabled model sources: {}", list_sources.join(", ")).unwrap();
    }
    let enabled = enabled.unwrap_or_else(|| vec![selected.clone()]);
    if !enabled.contains(&selected) {
        return Err("the enabled models must include the default alias. Add it to models.".into());
    }

    let mut providers = BTreeMap::new();
    let mut model_ids = BTreeMap::new();
    for alias in enabled {
        let (model, model_source) = &catalog[&alias];
        let (account, account_source) = bindings.get(&model.account).ok_or(
            "enabled model references an undefined account. Bind it in config.local.toml or the Profile local TOML.",
        )?;
        let provider = &account.provider;
        let provider_id = provider.to_ascii_lowercase();
        if providers
            .insert(provider_id.clone(), &model.account)
            .is_some_and(|old| old != &model.account)
        {
            return Err("enabled accounts must use distinct Pi provider IDs.".into());
        }
        if model_ids
            .insert((provider_id, model.id.to_lowercase()), &model.id)
            .is_some_and(|old| old != &model.id)
        {
            return Err(
                "enabled model IDs on one Pi provider must differ beyond letter case.".into(),
            );
        }
        writeln!(
            report,
            "Model {alias}: {model_source}; account {}: {account_source}",
            model.account
        )
        .unwrap();
        plan.accounts.insert(model.account.clone(), account.clone());
        plan.models.push((alias, model.clone()));
    }
    plan.model = Some(selected);
    Ok((plan, report))
}

pub fn base(
    layers: config::Layers,
    config: &Path,
    root: &Path,
    previous: &Plan,
) -> Result<(Plan, String)> {
    let (mut plan, mut report) = source(layers)?;
    plan.owners.clone_from(&previous.owners);
    let Some(selected) = plan.model.as_deref() else {
        return Ok((plan, report));
    };
    let keys = pi::keys(config, &plan.accounts, |_| true)?;
    let unavailable: Vec<_> = plan
        .accounts
        .iter()
        .filter(|(name, account)| account.mode != Mode::Native && !keys.contains_key(name.as_str()))
        .map(|(name, _)| name.clone())
        .collect();
    for name in unavailable {
        if plan.route(selected)?.0.account == name {
            return Err(format!(
                "required account {name} has no credential. Set its configured source and reapply."
            ));
        }
        if let Some(source) = plan
            .accounts
            .remove(&name)
            .and_then(|account| account.key_env)
        {
            plan.env.insert(source, None);
        }
        writeln!(
            report,
            "Optional account {name} unavailable: set its configured credential and reapply."
        )
        .unwrap();
    }
    plan.models
        .retain(|(_, model)| plan.accounts.contains_key(&model.account));

    for (name, account) in &plan.accounts {
        let provider = &account.provider;
        let claim = plan
            .owners
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(provider));
        if let Some((id, (old_name, old_account))) = claim {
            if account.mode == Mode::Native {
                return Err("Pi provider ID belongs to an explicit binding. Select a different native provider.".into());
            }
            if id != provider || old_name != name || old_account != account {
                return Err("Pi provider ID already belongs to another binding. Choose a new custom provider ID.".into());
            }
        } else if account.mode != Mode::Native {
            plan.owners
                .insert(provider.clone(), (name.clone(), account.clone()));
        }
    }
    pi::check_auth(root, &plan)?;
    Ok((plan, report))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Project {
    common: Choice,
    hosts: config::Hosts<Choice>,
    profiles: BTreeMap<String, Choice>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    model: Option<String>,
    proxy: Option<String>,
}

pub struct ProjectError {
    pub message: String,
    pub unreadable: bool,
}

impl From<String> for ProjectError {
    fn from(message: String) -> Self {
        Self {
            message,
            unreadable: false,
        }
    }
}

pub fn overlay(
    config: &Path,
    name: &str,
    project: &Path,
    id: &str,
    plan: &Plan,
) -> std::result::Result<(Overlay, String), ProjectError> {
    let local = config.join("projects");
    let local_file = format!("{id}.toml");
    let local_label = format!("L6 projects/{local_file}");
    let profile_selector = format!("profiles.{name}");
    let mut overlay = Overlay::default();
    let (mut model_report, mut proxy_report) = (String::new(), String::new());
    for (dir, file, label, shared) in [
        (project, ".pryce.toml", "L5 .pryce.toml", true),
        (
            local.as_path(),
            local_file.as_str(),
            local_label.as_str(),
            false,
        ),
    ] {
        let Some(mut layer) = config::read_toml::<Project>(
            dir,
            file,
            label,
            "Use model selection in project selectors, with proxy selection only in L6.",
        )
        .map_err(|message| ProjectError {
            // The TOML reader prefixes I/O errors with the label and parse errors with "invalid".
            unreadable: message
                .strip_prefix(label)
                .is_some_and(|rest| rest.starts_with(':')),
            message,
        })?
        else {
            continue;
        };
        if shared
            && [&layer.common, &layer.hosts.pi]
                .into_iter()
                .chain(layer.profiles.values())
                .any(|choice| choice.proxy.is_some())
        {
            return Err(String::from("proxy selection is unsupported in L5 .pryce.toml. Move it to the L6 local project file.").into());
        }
        for (selector, choice) in [
            ("common", layer.common),
            ("hosts.pi", layer.hosts.pi),
            (
                profile_selector.as_str(),
                layer.profiles.remove(name).unwrap_or_default(),
            ),
        ] {
            let source = format!("{label} [{selector}]");
            if let Some(proxy) = choice.proxy {
                check_proxy_choice(&plan.proxies, &proxy, &source, false)?;
                proxy_report = format!("Project proxy {proxy}: {source}\n");
                overlay.proxy = Some(proxy);
            }
            if let Some(alias) = choice.model {
                let base = plan.model.as_deref().ok_or_else(|| format!(
                    "{source} cannot select a model without a Profile default. Set the Profile model first."
                ))?;
                let hint = format!(
                    "Set the model per Profile, for example in [{profile_selector}]. Remove any incompatible [common] or [hosts.pi] selection."
                );
                let (model, _) = plan
                    .route(&alias)
                    .map_err(|_| format!("{source} selects a model that is not enabled. {hint}"))?;
                if model.account != plan.route(base)?.0.account {
                    return Err(format!(
                        "{source} must select a model from the same account as the Profile default. {hint}"
                    ).into());
                }
                model_report = format!("Project model {alias}: {source}\n");
                overlay.selection = Some(alias);
            }
        }
    }
    Ok((overlay, model_report + &proxy_report))
}
