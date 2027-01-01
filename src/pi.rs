use crate::{
    Result,
    fs::{self, Dir, FILE_LIMIT, Identity},
    resolve::{Accounts, Mode, Plan},
};
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fmt::Write,
    io::Read,
    os::unix::fs::MetadataExt,
    path::Path,
    process::Command,
};

const INTERNAL_KEY: &str = "PRYCE_PI_KEY_";
const MODELS: &str = "models.json";

unsafe extern "C" {
    fn geteuid() -> u32;
}

// Pi 1.12.0 catalog, native login and endpoint-specific provider IDs.
pub fn builtin(provider: &str) -> bool {
    const IDS: &str = "amazon-bedrock ant-ling anthropic azure azure-openai-responses baseten
        cerebras cloudflare-ai-gateway cloudflare-workers-ai deepseek fireworks github-copilot
        google google-ai-ultra google-antigravity google-gemini-cli google-vertex groq huggingface
        kimi-coding llama-cpp meta minimax minimax-cn mistral moonshotai moonshotai-cn nvidia
        openai openai-codex opencode opencode-go openrouter qwen qwen-token-plan qwen-token-plan-cn
        qwen-token-plan-individual qwen-token-plan-individual-cn radius together typesafe
        vercel-ai-gateway xai xiaomi xiaomi-token-plan-ams xiaomi-token-plan-cn xiaomi-token-plan-sgp
        zai zai-coding-cn";
    IDS.split_whitespace()
        .any(|id| id.eq_ignore_ascii_case(provider))
}

fn key_name(provider: &str) -> String {
    // Encoding is injective even for IDs differing only in case or separators.
    let mut name = INTERNAL_KEY.to_owned();
    for byte in provider.bytes() {
        write!(name, "{byte:02X}").unwrap();
    }
    name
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

fn json_file<T: for<'de> serde::Deserialize<'de> + Default>(
    dir: &Dir,
    name: &str,
) -> Result<(Option<Vec<u8>>, T)> {
    let bytes = fs::read(&dir.entry(name)).map_err(|error| fs::error(name, error))?;
    let data = match bytes.as_deref() {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => serde_json::from_slice(bytes)
            .map_err(|_| format!("invalid {name}. Repair the native Pi JSON file."))?,
        _ => T::default(),
    };
    Ok((bytes, data))
}

pub fn check_auth(root: &Path, plan: &Plan) -> Result<()> {
    if plan
        .accounts
        .values()
        .all(|account| account.mode == Mode::Native)
    {
        return Ok(());
    }
    let Some(dir) = Dir::open(root, false).map_err(|error| fs::error("Pi native root", error))?
    else {
        return Ok(());
    };
    let (_, auth) = json_file::<BTreeMap<String, IgnoredAny>>(&dir, "auth.json")?;
    for (name, account) in &plan.accounts {
        if account.mode != Mode::Native && auth.contains_key(&account.provider) {
            return Err(format!(
                "native Pi credential for provider {} conflicts with explicit account {name}. Resolve it in Pi or choose a distinct provider ID.",
                account.provider,
            ));
        }
    }
    Ok(())
}

fn rows(plan: &Plan) -> Result<Map<String, Value>> {
    let mut rows = Map::new();
    for (_, model) in &plan.models {
        let account = plan
            .accounts
            .get(&model.account)
            .ok_or("invalid Pi account in the published plan. Reapply the Profile.")?;
        if account.mode != Mode::Native {
            let row = rows.entry(&account.provider).or_insert_with(|| {
                json!({
                    "api": "openai-completions",
                    "baseUrl": account.base_url,
                    "apiKey": format!("${}", key_name(&account.provider)),
                    "models": [],
                })
            });
            let models = row["models"].as_array_mut().expect("generated model list");
            let item = json!({ "id": model.id });
            if !models.contains(&item) {
                models.push(item);
            }
        }
    }
    Ok(rows)
}

fn model_dir(root: &Path) -> Result<Option<Dir>> {
    Dir::open(root, false).map_err(|error| fs::error("Pi native root", error))
}

fn model_identity(path: &Path) -> Result<Option<Identity>> {
    fs::file_identity(path).map_err(|error| fs::error(MODELS, error))
}

fn stage_name(token: &str) -> String {
    format!(".pryce-{token}-models.json")
}

pub struct ModelChange {
    dir: Option<Dir>,
    original: Option<Vec<u8>>,
    original_id: Option<Identity>,
    bytes: Vec<u8>,
}

impl ModelChange {
    pub fn publish(self, token: &str, record: impl FnOnce(Identity) -> Result<()>) -> Result<()> {
        let dir = self
            .dir
            .ok_or("Pi native root is missing. Reapply the Profile.")?;
        let path = dir.entry(MODELS);
        let stage = dir.entry(stage_name(token));
        fs::write_new(&stage, &self.bytes)
            .and_then(|()| dir.sync())
            .map_err(|error| fs::error("cannot stage models.json", error))?;
        let id = model_identity(&stage)?.ok_or("staged models.json is missing")?;
        record(id)?;
        if model_identity(&path)? != self.original_id
            || fs::read(&path).map_err(|error| fs::error(MODELS, error))? != self.original
            || model_identity(&stage)? != Some(id)
            || fs::read(&stage)
                .map_err(|error| fs::error(MODELS, error))?
                .as_deref()
                != Some(self.bytes.as_slice())
        {
            return Err(
                "models.json changed during publication. Check the file and run clean, then apply."
                    .into(),
            );
        }
        let replaced = if self.original_id.is_some() {
            std::fs::rename(&stage, &path)
        } else {
            fs::publish_file(&stage, &path)
        };
        replaced
            .and_then(|()| dir.sync())
            .map_err(|error| fs::error("cannot publish models.json", error))
    }
}

pub fn model_change(
    root: &Path,
    before: &Plan,
    after: &Plan,
    repair: bool,
) -> Result<Option<ModelChange>> {
    check_auth(root, after)?;
    compare_models(root, before, after, repair)
}

fn compare_models(
    root: &Path,
    before: &Plan,
    after: &Plan,
    repair: bool,
) -> Result<Option<ModelChange>> {
    let rows_before = rows(before)?;
    let rows_after = rows(after)?;
    let providers: BTreeSet<_> = rows_before.keys().chain(rows_after.keys()).collect();
    if providers.is_empty() {
        return Ok(None);
    }
    let dir = model_dir(root)?;
    let (original_id, original, mut file) = match &dir {
        Some(dir) => {
            let id = model_identity(&dir.entry(MODELS))?;
            let (bytes, file) = json_file::<Map<String, Value>>(dir, MODELS)?;
            (id, bytes, file)
        }
        None => (None, None, Map::new()),
    };
    let rows = file
        .entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("invalid providers in models.json. Repair the native Pi JSON file.")?;
    let path = root.join(MODELS);
    let profile = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("<profile>");
    let repair_commands = format!(
        "Run 'pryce clean {profile}' and then 'pryce apply {profile}' with the owning configuration and data directories."
    );
    let mut changed = false;
    for provider in providers {
        if before
            .owners
            .get(provider)
            .zip(after.owners.get(provider))
            .is_some_and(|(old, new)| old != new)
        {
            return Err(format!(
                "Pi provider {provider} already belongs to another binding. Choose a new custom provider ID."
            ));
        }
        if rows
            .keys()
            .any(|key| key != provider && key.eq_ignore_ascii_case(provider))
        {
            return Err(format!(
                "{path:?} has an ID that differs only by case from Pi provider {provider}. Back up the conflicting row and give it a distinct ID, or choose an unused ID for a new binding."
            ));
        }
        let current = rows.get(provider);
        let expected = rows_before.get(provider);
        let desired = rows_after.get(provider);
        if current != expected {
            match (current, expected) {
                (None, Some(_)) if repair => {}
                (None, Some(_)) => {
                    return Err(format!(
                        "{path:?} is missing managed Pi provider {provider}. {repair_commands}"
                    ));
                }
                (Some(_), Some(_)) => {
                    return Err(format!(
                        "{path:?} has a changed managed Pi provider {provider}. Back up the edited row and move it out of providers. {repair_commands}"
                    ));
                }
                _ => {
                    return Err(format!(
                        "{path:?} has an unowned Pi provider {provider}. Keep your user row and choose an unused provider ID."
                    ));
                }
            }
        }
        if current != desired {
            changed = true;
            if let Some(desired) = desired {
                rows.insert(provider.clone(), desired.clone());
            } else {
                rows.remove(provider);
            }
        }
    }
    if !changed {
        return Ok(None);
    }
    let bytes = serde_json::to_vec_pretty(&file).map_err(|_| "cannot encode Pi models.json")?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err("the updated models.json would exceed the supported file size".into());
    }
    Ok(Some(ModelChange {
        dir,
        original,
        original_id,
        bytes,
    }))
}

pub fn pending_plan<'a>(
    root: &Path,
    token: &str,
    receipt: Identity,
    before: &'a Plan,
    after: &'a Plan,
) -> Result<&'a Plan> {
    let uncertain = "cannot establish which managed Pi rows were published to models.json. Preserve the native files and restore the recorded publication or use a separate Profile.";
    let dir = model_dir(root)?.ok_or(uncertain)?;
    let staged = model_identity(&dir.entry(stage_name(token)))?;
    let live = model_identity(&dir.entry(MODELS))?;
    let (expected, other) = match (staged, live) {
        (Some(id), live) if id == receipt && live != Some(id) => (before, after),
        (None, Some(id)) if id == receipt => (after, before),
        _ => return Err(uncertain.into()),
    };
    // Validate a whole generation, including rows introduced or removed by the other plan.
    compare_models(root, expected, other, true)?;
    Ok(expected)
}

pub fn discard_stage(
    root: &Path,
    token: &str,
    receipt: Identity,
    before: &Plan,
    after: &Plan,
) -> Result<()> {
    if let Some(dir) = model_dir(root)? {
        let path = dir.entry(stage_name(token));
        if fs::file_identity(&path).is_ok_and(|id| id == Some(receipt))
            && let Some(change) = compare_models(root, before, after, true)?
            && fs::read(&path).is_ok_and(|bytes| bytes.as_deref() == Some(change.bytes.as_slice()))
            && fs::file_identity(&path).is_ok_and(|id| id == Some(receipt))
        {
            std::fs::remove_file(path)
                .and_then(|()| dir.sync())
                .map_err(|error| fs::error("cannot remove staged models.json", error))?;
        }
    }
    Ok(())
}

pub fn sync(root: &Path, before: &Plan, after: &Plan, write: bool) -> Result<()> {
    if let Some(change) = model_change(root, before, after, false)?
        && write
    {
        change.publish(&fs::token(), |_| Ok(()))?;
    }
    Ok(())
}

pub fn prepare(
    cmd: &mut Command,
    args: &[OsString],
    config: &Path,
    root: &Path,
    plan: &Plan,
    selection: Option<&str>,
) -> Result<()> {
    let selection = selection.or(plan.model.as_deref());
    for arg in args.iter().take_while(|arg| *arg != "--") {
        let flag = arg
            .as_encoded_bytes()
            .split(|byte| *byte == b'=')
            .next()
            .unwrap_or_default();
        if flag == b"--agent-dir"
            || (selection.is_some()
                && matches!(
                    flag,
                    b"--provider" | b"--model" | b"--models" | b"--api-key"
                ))
        {
            let option = std::str::from_utf8(flag).expect("recognized Pi option is ASCII");
            return Err(format!(
                "caller option {option} conflicts with the published Pi Profile. Remove this option."
            ));
        }
    }
    sync(root, plan, plan, false)?;
    let included = |name: &str| plan.models.iter().any(|(_, model)| model.account == name);
    let keys = keys(config, &plan.accounts, included)?;
    for (key, value) in &plan.env {
        if let Some(value) = value {
            cmd.env(key, value);
        } else {
            cmd.env_remove(key);
        }
    }
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(INTERNAL_KEY.as_bytes()) {
            cmd.env_remove(name);
        }
    }
    for (name, account) in &plan.accounts {
        if let Some(source) = &account.key_env {
            cmd.env_remove(source);
        }
        if account.mode != Mode::Native && included(name) {
            let key = keys.get(name.as_str()).ok_or_else(|| {
                format!("published account {name} has no credential. Restore its source or reapply the Profile to omit optional routes.")
            })?;
            cmd.env(key_name(&account.provider), key);
        }
    }
    if let Some(alias) = selection {
        let (model, account) = plan.route(alias)?;
        cmd.args(["--provider", &account.provider, "--model", &model.id]);
    }
    Ok(())
}
