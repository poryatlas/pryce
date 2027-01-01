use crate::{
    Result,
    assets::Selection,
    config,
    fs::{self, Dir, FILE_LIMIT},
    pi,
    project::Overlay,
    proxy::{self, Proxies},
    report::{Checked, Reason},
    valid_name,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write,
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
};

unsafe extern "C" {
    fn geteuid() -> u32;
}

pub type Catalog = BTreeMap<String, Model>;
pub type Accounts = BTreeMap<String, Account>;
pub type Environment = BTreeMap<String, String>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level_map: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compat: Option<Compat>,
}

impl Model {
    fn customized(&self) -> bool {
        self.reasoning.is_some() || self.thinking_level_map.is_some() || self.compat.is_some()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Compat {
    #[serde(skip_serializing_if = "Option::is_none")]
    supports_store: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens_field: Option<MaxTokensField>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum MaxTokensField {
    MaxTokens,
    MaxCompletionTokens,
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
    #[serde(default, skip_serializing_if = "Selection::is_empty")]
    pub assets: Selection,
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
    skills: Option<ModelList>,
    prompts: Option<ModelList>,
    rules: Option<ModelList>,
    playbooks: Option<ModelList>,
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

impl ModelList {
    fn apply(
        self,
        items: &mut Vec<String>,
        sources: &mut Vec<String>,
        field: &str,
        source: &str,
        known: impl Fn(&str) -> bool,
    ) -> Result<()> {
        match self {
            Self::Replace(list) if list.iter().all(|id| known(id)) => {
                if list.iter().collect::<BTreeSet<_>>().len() != list.len() {
                    return Err(format!(
                        "duplicate {field} entry in {source}. List each ID once."
                    ));
                }
                *items = list;
                sources.clear();
            }
            Self::Edit { add, remove } if add.iter().chain(&remove).all(|id| known(id)) => {
                if add.iter().any(|id| remove.contains(id)) {
                    return Err(format!(
                        "{field} add/remove overlap in {source}. Use each ID in one operation."
                    ));
                }
                items.retain(|id| !remove.contains(id));
                for id in add {
                    if !items.contains(&id) {
                        items.push(id);
                    }
                }
            }
            _ => {
                return Err(format!(
                    "invalid or unavailable {field} entry in {source}. Use permitted IDs."
                ));
            }
        }
        sources.push(source.into());
        Ok(())
    }
}

type AssetSources = BTreeMap<&'static str, Vec<String>>;

fn select_assets(
    selected: &mut Selection,
    sources: &mut AssetSources,
    lists: impl IntoIterator<Item = (&'static str, Option<ModelList>)>,
    source: &str,
    base: Option<&Selection>,
) -> Result<()> {
    for (kind, list) in lists {
        let Some(list) = list else { continue };
        let inherited = base.and_then(|assets| assets.get(kind));
        if base.is_some() && inherited.is_none() {
            return Err(format!(
                "{source} selects {kind} without an explicit Profile selection. Set {kind} in the Profile layers first."
            ));
        }
        let items = selected
            .entry(kind.into())
            .or_insert_with(|| inherited.cloned().unwrap_or_default());
        let known = |id: &str| match inherited {
            Some(ids) => ids.iter().any(|allowed| allowed == id),
            None if kind == "playbooks" => id
                .split_once('/')
                .is_some_and(|(category, name)| valid_name(category) && valid_name(name)),
            None => valid_name(id),
        };
        list.apply(items, sources.entry(kind).or_default(), kind, source, known)?;
    }
    Ok(())
}

#[derive(Serialize)]
pub struct Provenance {
    field: String,
    source: String,
    #[serde(skip)]
    continuation: bool,
}

#[derive(Default, Serialize)]
#[serde(transparent)]
pub struct Sources(Vec<Provenance>);

impl Sources {
    fn add(&mut self, field: String, source: impl Into<String>) {
        self.0.push(Provenance {
            field,
            source: source.into(),
            continuation: false,
        });
    }

    pub fn extend(&mut self, sources: Self) {
        self.0.extend(sources.0);
    }
}

impl std::fmt::Display for Sources {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (index, entry) in self.0.iter().enumerate() {
            if index > 0 {
                out.write_str(if entry.continuation { "; " } else { "\n" })?;
            }
            write!(out, "{}: {}", entry.field, entry.source)?;
        }
        Ok(())
    }
}

fn report_assets(report: &mut Sources, prefix: &str, sources: AssetSources) {
    for (kind, sources) in sources {
        report.add(format!("{prefix}{kind} sources"), sources.join(", "));
    }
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

pub fn install_policy(
    (global, local, _, _): &config::Layers,
) -> Checked<(Proxies, Option<String>)> {
    let choice = local
        .hosts
        .pi
        .proxy
        .as_ref()
        .or(local.common.proxy.as_ref())
        .or(global.hosts.pi.proxy.as_ref())
        .or(global.common.proxy.as_ref());
    proxy::validate(&local.proxies, choice.map(String::as_str)).map_err(|error| {
        Reason::InstallPolicy.err(format!("Global L1/L2 install policy: {error}"))
    })?;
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

pub fn source((global, local, profile, private): config::Layers) -> Result<(Plan, Sources)> {
    let mut report = Sources::default();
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
            if !model.valid_thinking_map() {
                return Err(format!(
                    "invalid thinkingLevelMap in {source}. Set reasoning = true and use supported thinking levels."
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
        report.add(format!("Environment {key}"), source);
        plan.env.insert(key, value);
    }
    let mut default = None;
    let mut enabled = None::<Vec<String>>;
    let mut list_sources = Vec::new();
    let mut asset_sources = AssetSources::new();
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
                skills: local.hosts.pi.skills,
                prompts: local.hosts.pi.prompts,
                rules: local.hosts.pi.rules,
                playbooks: None,
            },
        ),
        ("L3 settings", profile.settings),
        ("L4 settings", private.settings),
    ] {
        if settings.playbooks.is_some() && !matches!(source, "L1 common" | "L2 common") {
            return Err(format!(
                "playbooks are unsupported in {source}. Select them in global [common]."
            ));
        }
        select_assets(
            &mut plan.assets,
            &mut asset_sources,
            [
                ("skills", settings.skills),
                ("prompts", settings.prompts),
                ("rules", settings.rules),
                ("playbooks", settings.playbooks),
            ],
            source,
            None,
        )?;
        if let Some(choice) = settings.proxy {
            check_proxy_choice(&plan.proxies, &choice, source, true)?;
            plan.proxy = Some(choice);
            proxy_source = Some(source);
        }
        let known = |alias: &str| catalog.contains_key(alias);
        if let Some(alias) = settings.model {
            if !known(&alias) {
                return Err(format!(
                    "unknown default model in {source}. Select a defined alias."
                ));
            }
            default = Some((alias, source));
        }
        if let Some(list) = settings.models {
            let items =
                enabled.get_or_insert_with(|| default.iter().map(|(m, _)| m.clone()).collect());
            list.apply(items, &mut list_sources, "enabled model", source, known)?;
        }
    }
    if let Some((choice, source)) = plan.proxy.as_ref().zip(proxy_source) {
        report.add(format!("Proxy {choice}"), source);
    }
    report_assets(&mut report, "", asset_sources);

    let Some((selected, source)) = default else {
        return Ok((plan, report));
    };
    report.add(format!("Default model {selected}"), source);
    if !list_sources.is_empty() {
        report.add("Enabled model sources".into(), list_sources.join(", "));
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
        if model.customized() && account.mode == Mode::Native {
            return Err(format!(
                "Model {alias} in {model_source} has Pi options that require an explicit openai-completions account."
            ));
        }
        let provider = &account.provider;
        let provider_id = provider.to_ascii_lowercase();
        if providers
            .insert(provider_id.clone(), &model.account)
            .is_some_and(|old| old != &model.account)
        {
            return Err("enabled accounts must use distinct Pi provider IDs.".into());
        }
        if model_ids
            .insert((provider_id, model.id.to_lowercase()), model)
            .is_some_and(|old| old != model)
        {
            return Err("conflicting definitions for enabled model aliases on one Pi provider. Use identical definitions or model IDs that differ beyond letter case.".into());
        }
        report.add(format!("Model {alias}"), *model_source);
        report.0.push(Provenance {
            field: format!("account {}", model.account),
            source: (*account_source).into(),
            continuation: true,
        });
        plan.accounts.insert(model.account.clone(), account.clone());
        plan.models.push((alias, model.clone()));
    }
    plan.model = Some(selected);
    Ok((plan, report))
}

fn secrets(config: &Path) -> Result<BTreeMap<String, String>> {
    let invalid =
        "invalid secrets.toml. Use a regular user-owned 0600 file with top-level string entries.";
    let Some(dir) = Dir::open(config, false).map_err(|_| invalid)? else {
        return Ok(BTreeMap::new());
    };
    let Some(file) = fs::open_regular(&dir.entry("secrets.toml")).map_err(|_| invalid)? else {
        return Ok(BTreeMap::new());
    };
    let metadata = file.metadata().map_err(|_| invalid)?;
    // geteuid reads process metadata without taking any arguments.
    if !metadata.is_file()
        || metadata.uid() != unsafe { geteuid() }
        || metadata.mode() & 0o7777 != 0o600
    {
        return Err(invalid.into());
    }
    let mut contents = String::new();
    file.take(FILE_LIMIT + 1)
        .read_to_string(&mut contents)
        .map_err(|_| invalid)?;
    if contents.len() as u64 > FILE_LIMIT {
        return Err(invalid.into());
    }
    toml::from_str(&contents).map_err(|_| invalid.into())
}

pub fn keys<'a>(
    config: &Path,
    accounts: &'a Accounts,
    included: impl Fn(&str) -> bool,
) -> Result<BTreeMap<&'a str, String>> {
    let accounts = accounts.iter().filter(|(name, _)| included(name));
    let secrets = if accounts
        .clone()
        .any(|(_, account)| account.mode == Mode::Secret)
    {
        secrets(config)?
    } else {
        BTreeMap::new()
    };
    Ok(accounts
        .filter_map(|(name, account)| {
            let value = match account.mode {
                Mode::Native => None,
                Mode::Env => account.key_env.as_ref().and_then(|key| env::var(key).ok()),
                Mode::Secret => account
                    .secret
                    .as_ref()
                    .and_then(|key| secrets.get(key).cloned()),
            }?;
            (!value.trim().is_empty() && !value.chars().any(char::is_control))
                .then_some((name.as_str(), value))
        })
        .collect())
}

pub fn unavailable(plan: &Plan, keys: &BTreeMap<&str, String>) -> Vec<String> {
    plan.accounts
        .iter()
        .filter(|(name, account)| account.mode != Mode::Native && !keys.contains_key(name.as_str()))
        .map(|(name, _)| name.clone())
        .collect()
}

pub fn omit_accounts(plan: &mut Plan, names: &[String]) {
    for name in names {
        if let Some(source) = plan
            .accounts
            .remove(name)
            .and_then(|account| account.key_env)
        {
            plan.env.insert(source, None);
        }
    }
    plan.models
        .retain(|(_, model)| plan.accounts.contains_key(&model.account));
}

pub fn bind(plan: &mut Plan, previous: &Plan) -> Checked<()> {
    plan.owners.clone_from(&previous.owners);

    for (name, account) in &plan.accounts {
        let provider = &account.provider;
        let claim = plan
            .owners
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(provider));
        if let Some((id, (old_name, old_account))) = claim {
            if account.mode == Mode::Native {
                return Err(Reason::NativeBinding.err(
                    "Pi provider ID belongs to an explicit binding. Select a different native provider.",
                ));
            }
            if id != provider || old_name != name || old_account != account {
                return Err(Reason::NativeBinding.err(
                    "Pi provider ID already belongs to another binding. Choose a new custom provider ID.",
                ));
            }
        } else if account.mode != Mode::Native {
            plan.owners
                .insert(provider.clone(), (name.clone(), account.clone()));
        }
    }
    Ok(())
}

pub fn base(
    layers: config::Layers,
    config: &Path,
    root: &Path,
    previous: &Plan,
) -> Checked<(Plan, String)> {
    let (mut plan, sources) = source(layers)
        .map_err(|error| Reason::ConfigInvalid.err(format!("configuration error: {error}")))?;
    let mut report = sources.to_string();
    if !report.is_empty() {
        report.push('\n');
    }
    let keys = keys(config, &plan.accounts, |_| true)
        .map_err(|error| Reason::CredentialUnavailable.err(error))?;
    let missing = unavailable(&plan, &keys);
    for name in &missing {
        if plan.model.as_deref().is_some_and(|alias| {
            plan.route(alias)
                .is_ok_and(|(model, _)| &model.account == name)
        }) {
            return Err(Reason::CredentialUnavailable.err(format!(
                "required account {name} has no credential. Set its configured source and reapply."
            )));
        }
        writeln!(
            report,
            "Optional account {name} unavailable: set its configured credential and reapply."
        )
        .unwrap();
    }
    omit_accounts(&mut plan, &missing);
    bind(&mut plan, previous)?;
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
    skills: Option<ModelList>,
    prompts: Option<ModelList>,
    rules: Option<ModelList>,
}

pub fn overlay_sources(
    config: &Path,
    name: &str,
    project: &Path,
    id: &str,
    plan: &Plan,
) -> Checked<(Overlay, Sources)> {
    let local = config.join("projects");
    let local_file = format!("{id}.toml");
    let local_label = format!("L6 projects/{local_file}");
    let profile_selector = format!("profiles.{name}");
    let mut overlay = Overlay::default();
    let (mut model_source, mut proxy_source) = (None, None);
    let mut asset_sources = AssetSources::new();
    let invalid = |error: String| Reason::ProjectInvalidConfig.err(error);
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
            "Select a model, skills, prompts or rules in project selectors. Select a proxy only in L6.",
        )
        .map_err(|mut failure| {
            failure.reason = if failure.reason == Reason::ConfigUnreadable {
                Reason::ProjectUnreadable
            } else {
                Reason::ProjectInvalidConfig
            };
            failure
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
            return Err(Reason::ProjectInvalidConfig.err(
                "proxy selection is unsupported in L5 .pryce.toml. Move it to the L6 local project file.",
            ));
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
            select_assets(
                &mut overlay.assets,
                &mut asset_sources,
                [
                    ("skills", choice.skills),
                    ("prompts", choice.prompts),
                    ("rules", choice.rules),
                ],
                &source,
                Some(&plan.assets),
            )
            .map_err(invalid)?;
            if let Some(proxy) = choice.proxy {
                check_proxy_choice(&plan.proxies, &proxy, &source, false).map_err(invalid)?;
                proxy_source = Some(source.clone());
                overlay.proxy = Some(proxy);
            }
            if let Some(alias) = choice.model {
                let base = plan.model.as_deref().ok_or_else(|| {
                    Reason::ProjectInvalidConfig.err(format!(
                        "{source} cannot select a model without a Profile default. Set the Profile model first."
                    ))
                })?;
                let hint = format!(
                    "Set the model per Profile, for example in [{profile_selector}]. Remove any incompatible [common] or [hosts.pi] selection."
                );
                let (model, _) = plan.route(&alias).map_err(|_| {
                    Reason::ProjectInvalidConfig.err(format!(
                        "{source} selects a model that is not enabled. {hint}"
                    ))
                })?;
                if model.account != plan.route(base).map_err(invalid)?.0.account {
                    return Err(Reason::ProjectInvalidConfig.err(format!(
                        "{source} must select a model from the same account as the Profile default. {hint}"
                    )));
                }
                model_source = Some(source);
                overlay.selection = Some(alias);
            }
        }
    }
    let mut report = Sources::default();
    if let Some((alias, source)) = overlay.selection.as_ref().zip(model_source) {
        report.add(format!("Project model {alias}"), source);
    }
    if let Some((proxy, source)) = overlay.proxy.as_ref().zip(proxy_source) {
        report.add(format!("Project proxy {proxy}"), source);
    }
    report_assets(&mut report, "Project ", asset_sources);
    Ok((overlay, report))
}
