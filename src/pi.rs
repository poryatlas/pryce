use crate::{
    Result,
    assets::{self, Selection},
    fs::{self, Dir, FILE_LIMIT, Identity},
    report::{Checked, Reason},
    resolve::{self, Mode, Model, Plan},
};
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fmt::Write,
    path::{Path, PathBuf},
    process::Command,
};

const INTERNAL_KEY: &str = "PRYCE_PI_KEY_";
const MODELS: &str = "models.json";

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

fn json_file<T: for<'de> serde::Deserialize<'de> + Default>(
    dir: &Dir,
    name: &str,
    reason: Reason,
) -> Checked<(Option<Vec<u8>>, T)> {
    let bytes = fs::read(&dir.entry(name)).map_err(|e| reason.io(name, e))?;
    let data = match bytes.as_deref() {
        Some(bytes) if !bytes.iter().all(u8::is_ascii_whitespace) => serde_json::from_slice(bytes)
            .map_err(|_| reason.err(format!("invalid {name}. Repair the native Pi JSON file.")))?,
        _ => T::default(),
    };
    Ok((bytes, data))
}

pub fn check_auth(root: &Path, plan: &Plan) -> Checked<()> {
    if plan
        .accounts
        .values()
        .all(|account| account.mode == Mode::Native)
    {
        return Ok(());
    }
    let Some(dir) = model_dir(root)? else {
        return Ok(());
    };
    let (_, auth) =
        json_file::<BTreeMap<String, IgnoredAny>>(&dir, "auth.json", Reason::NativeAuthFormat)?;
    for (name, account) in &plan.accounts {
        if account.mode != Mode::Native && auth.contains_key(&account.provider) {
            return Err(Reason::NativeBinding.err(format!(
                "native Pi credential for provider {} conflicts with explicit account {name}. Resolve it in Pi or choose a distinct provider ID.",
                account.provider,
            )));
        }
    }
    Ok(())
}

impl Model {
    pub fn valid_thinking_map(&self) -> bool {
        const LEVELS: [&str; 5] = ["minimal", "low", "medium", "high", "xhigh"];
        self.thinking_level_map.as_ref().is_none_or(|map| {
            self.reasoning == Some(true)
                && map.iter().all(|(level, effort)| {
                    let effort = effort.as_str();
                    LEVELS.contains(&level.as_str())
                        && (LEVELS.contains(&effort) || matches!(effort, "none" | "max"))
                })
        })
    }

    fn pi_row(&self) -> Value {
        let mut row = serde_json::to_value(self).expect("Pi model serializes to JSON");
        let fields = row.as_object_mut().expect("generated Pi model row");
        fields.retain(|key, _| {
            matches!(
                key.as_str(),
                "id" | "reasoning" | "thinkingLevelMap" | "compat"
            )
        });
        row
    }
}

pub fn rows(plan: &Plan) -> Checked<Map<String, Value>> {
    let mut rows = Map::new();
    for (_, model) in &plan.models {
        let account = plan.accounts.get(&model.account).ok_or_else(|| {
            Reason::PublicationDamaged
                .err("invalid Pi account in the published plan. Reapply the Profile.")
        })?;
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
            let item = model.pi_row();
            if !models.contains(&item) {
                models.push(item);
            }
        }
    }
    Ok(rows)
}

pub fn model_dir(root: &Path) -> Checked<Option<Dir>> {
    Dir::open(root, false).map_err(|e| Reason::Ownership.io("Pi native root", e))
}

pub fn model_identity(path: &Path) -> Checked<Option<Identity>> {
    fs::file_identity(path).map_err(|e| Reason::NativeModelsFormat.io(MODELS, e))
}

pub fn stage_name(token: &str) -> String {
    format!(".pryce-{token}-models.json")
}

pub struct ModelChange {
    dir: Option<Dir>,
    pub original: Option<Vec<u8>>,
    original_id: Option<Identity>,
    pub bytes: Vec<u8>,
}

impl ModelChange {
    pub fn publish(self, token: &str, record: impl FnOnce(Identity) -> Checked<()>) -> Checked<()> {
        let missing_root = "Pi native root is missing. Reapply the Profile.";
        let dir = self
            .dir
            .as_ref()
            .ok_or_else(|| Reason::Ownership.err(missing_root))?;
        let stage = dir.entry(stage_name(token));
        let err = |label, e| Reason::NativeModelsFormat.io(label, e);
        fs::write_new(&stage, &self.bytes)
            .and_then(|()| dir.sync())
            .map_err(|e| err("cannot stage models.json", e))?;
        let id = model_identity(&stage)?
            .ok_or_else(|| Reason::NativeModelsFormat.err("staged models.json is missing"))?;
        record(id)?;
        let path = dir.entry(MODELS);
        if model_identity(&path)? != self.original_id
            || fs::read(&path).map_err(|e| err(MODELS, e))? != self.original
            || model_identity(&stage)? != Some(id)
            || fs::read(&stage).map_err(|e| err(MODELS, e))?.as_deref()
                != Some(self.bytes.as_slice())
        {
            return Err(Reason::NativeReceipt.err(
                "models.json changed during publication. Preserve models.json and any staged Pi model files, then inspect the Profile state with 'pryce show'.",
            ));
        }
        let replaced = if self.original_id.is_some() {
            std::fs::rename(&stage, &path)
        } else {
            fs::publish_file(&stage, &path)
        };
        replaced
            .and_then(|()| dir.sync())
            .map_err(|e| err("cannot publish models.json", e))
    }
}

pub fn model_change(
    root: &Path,
    before: &Plan,
    after: &Plan,
    repair: bool,
) -> Checked<Option<ModelChange>> {
    check_auth(root, after)?;
    compare_models(root, before, after, repair)
}

pub fn compare_models(
    root: &Path,
    before: &Plan,
    after: &Plan,
    repair: bool,
) -> Checked<Option<ModelChange>> {
    let rows_before = rows(before)?;
    let rows_after = rows(after)?;
    let provider_ids: BTreeSet<_> = rows_before.keys().chain(rows_after.keys()).collect();
    if provider_ids.is_empty() {
        return Ok(None);
    }
    let dir = model_dir(root)?;
    let (original_id, original, mut file) = match &dir {
        Some(dir) => {
            let id = model_identity(&dir.entry(MODELS))?;
            let (bytes, file) =
                json_file::<Map<String, Value>>(dir, MODELS, Reason::NativeModelsFormat)?;
            (id, bytes, file)
        }
        None => (None, None, Map::new()),
    };
    let rows = providers(&mut file)?;
    let path = root.join(MODELS);
    let profile = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("<profile>");
    let repair_commands = format!(
        "Run 'pryce clean {profile}' and then 'pryce apply {profile}' with the owning configuration and data directories."
    );
    let mut changed = false;
    for provider in provider_ids {
        if before
            .owners
            .get(provider)
            .zip(after.owners.get(provider))
            .is_some_and(|(old, new)| old != new)
        {
            return Err(Reason::NativeBinding.err(format!(
                "Pi provider {provider} already belongs to another binding. Choose a new custom provider ID."
            )));
        }
        if rows
            .keys()
            .any(|key| key != provider && key.eq_ignore_ascii_case(provider))
        {
            return Err(Reason::NativeCaseConflict.err(format!(
                "Pi provider case conflict: {path:?} has an ID that differs only by case from Pi provider {provider}. Back up the conflicting row and give it a distinct ID, or choose an unused ID for a new binding."
            )));
        }
        let current = rows.get(provider);
        let expected = rows_before.get(provider);
        let desired = rows_after.get(provider);
        if current != expected {
            match (current, expected) {
                (None, Some(_)) if repair => {}
                (None, Some(_)) => {
                    return Err(Reason::NativeMissingRow.err(format!(
                        "missing managed Pi row: {path:?} is missing managed Pi provider {provider}. {repair_commands}"
                    )));
                }
                (Some(_), Some(_)) => {
                    return Err(Reason::NativeEditedRow.err(format!(
                        "changed managed Pi row: {path:?} has a changed managed Pi provider {provider}. Back up the edited row and move it out of providers. {repair_commands}"
                    )));
                }
                _ => {
                    return Err(Reason::NativeBinding.err(format!(
                        "Pi provider conflict: {path:?} has an unowned Pi provider {provider}. Keep your user row and choose an unused provider ID."
                    )));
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
    let bytes = encode_models(&file)?;
    Ok(Some(ModelChange {
        dir,
        original,
        original_id,
        bytes,
    }))
}

fn providers(file: &mut Map<String, Value>) -> Checked<&mut Map<String, Value>> {
    let invalid = "invalid providers in models.json. Repair the native Pi JSON file.";
    file.entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| Reason::NativeModelsFormat.err(invalid))
}

fn encode_models(file: &Map<String, Value>) -> Checked<Vec<u8>> {
    let bytes = serde_json::to_vec_pretty(file)
        .map_err(|_| Reason::NativeModelsFormat.err("cannot encode Pi models.json"))?;
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(Reason::NativeCapacity.err("the updated models.json would exceed 256 KiB"));
    }
    Ok(bytes)
}

pub fn staged(root: &Path, token: &str, receipt: Identity) -> Checked<Option<(Dir, PathBuf)>> {
    let msg = "cannot establish which managed Pi rows were published to models.json. Preserve the native files and restore the recorded publication or use a separate Profile.";
    let uncertain = || Reason::NativeReceipt.err(msg);
    let dir = model_dir(root)?.ok_or_else(uncertain)?;
    let path = dir.entry(stage_name(token));
    let staged_id =
        fs::file_identity(&path).map_err(|e| Reason::NativeReceipt.io("staged models.json", e))?;
    match (staged_id, model_identity(&dir.entry(MODELS))?) {
        (Some(id), live) if id == receipt && live != Some(id) => Ok(Some((dir, path))),
        (None, Some(id)) if id == receipt => Ok(None),
        _ => Err(uncertain()),
    }
}

pub fn pending_plan<'a>(
    root: &Path,
    token: &str,
    receipt: Identity,
    before: &'a Plan,
    after: &'a Plan,
) -> Checked<&'a Plan> {
    let (expected, other) = if staged(root, token, receipt)?.is_some() {
        (before, after)
    } else {
        (after, before)
    };
    // Validate a whole generation, including rows introduced or removed by the other plan.
    compare_models(root, expected, other, true)?;
    Ok(expected)
}

pub fn absent(root: &Path, before: &Plan) -> Checked<Vec<String>> {
    let expected = rows(before)?;
    if expected.is_empty() {
        return Ok(Vec::new());
    }
    let mut models = match model_dir(root)? {
        Some(dir) => json_file::<Map<String, Value>>(&dir, MODELS, Reason::NativeModelsFormat)?.1,
        None => Map::new(),
    };
    let providers = providers(&mut models)?;
    Ok(expected
        .into_iter()
        .map(|(id, _)| id)
        // A case variant is occupied and still needs the ownership check.
        .filter(|id| !providers.keys().any(|key| key.eq_ignore_ascii_case(id)))
        .collect())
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
    model_change(root, plan, plan, false).map_err(|e| e.detail)?;
    let included = |name: &str| plan.models.iter().any(|(_, model)| model.account == name);
    let keys = resolve::keys(config, &plan.accounts, included)?;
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

pub fn asset_args(
    cmd: &mut Command,
    dir: &Path,
    base: &Selection,
    overlay: Option<&Selection>,
) -> Result<()> {
    for (kind, disable, flag) in [
        ("skills", Some("--no-skills"), "--skill"),
        (
            "prompts",
            Some("--no-prompt-templates"),
            "--prompt-template",
        ),
        ("rules", None, "--append-system-prompt"),
    ] {
        if let Some(ids) = overlay.and_then(|o| o.get(kind)).or_else(|| base.get(kind)) {
            if let Some(disable) = disable {
                cmd.arg(disable);
            }
            for id in ids {
                cmd.arg(flag).arg(dir.join(assets::relative(kind, id)?));
            }
        }
    }
    Ok(())
}
