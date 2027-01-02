use crate::{
    Result,
    assets::{self, Selection},
    fs::{self, Dir, FILE_LIMIT, Identity},
    report::{Checked, IoReason, OrFail, Reason},
    resolve::{self, Mode, Model, Plan},
};
use Reason::*;
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::{OsStr, OsString},
    fmt::Write,
    path::{Path, PathBuf},
    process::Command,
};

type JsonMap = Map<String, Value>;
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
    provider
        .bytes()
        .fold(INTERNAL_KEY.to_owned(), |mut name, byte| {
            let _ = write!(name, "{byte:02X}");
            name
        })
}

fn json_file<T: for<'de> serde::Deserialize<'de> + Default>(
    dir: &Dir,
    name: &str,
    reason: Reason,
) -> Checked<(Option<Vec<u8>>, T)> {
    let bytes = fs::read(&dir.entry(name)).io_err(reason, name)?;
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
    let (_, auth) = json_file::<BTreeMap<String, IgnoredAny>>(&dir, "auth.json", NativeAuthFormat)?;
    for (name, account) in &plan.accounts {
        if account.mode != Mode::Native && auth.contains_key(&account.provider) {
            return NativeBinding.fail(format!(
                "native Pi credential for provider {} conflicts with explicit account {name}. Resolve it in Pi or choose a distinct provider ID.",
                account.provider,
            ));
        }
    }
    Ok(())
}

impl Model {
    pub fn valid_thinking_map(&self) -> bool {
        const LEVELS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
        self.thinking_level_map.as_ref().is_none_or(|map| {
            self.reasoning == Some(true)
                && map.iter().all(|(level, effort)| {
                    LEVELS[1..6].contains(&level.as_str()) && LEVELS.contains(&effort.as_str())
                })
        })
    }
}

pub fn rows(plan: &Plan) -> Checked<JsonMap> {
    let mut rows = JsonMap::new();
    for (_, model) in &plan.models {
        let account = plan.accounts.get(&model.account).or_fail(
            PublicationDamaged,
            "invalid Pi account in the published plan. Reapply the Profile.",
        )?;
        if account.mode == Mode::Native {
            continue;
        }
        let row = rows.entry(&account.provider).or_insert_with(|| {
            json!({
                "api": "openai-completions",
                "baseUrl": account.base_url,
                "apiKey": format!("${}", key_name(&account.provider)),
                "models": [],
            })
        });
        let mut item = serde_json::to_value(model).expect("Pi model serializes to JSON");
        item.as_object_mut().unwrap().remove("account");
        let models = row["models"].as_array_mut().unwrap();
        if !models.contains(&item) {
            models.push(item);
        }
    }
    Ok(rows)
}

pub fn model_dir(root: &Path) -> Checked<Option<Dir>> {
    Dir::open(root, false).io_err(Ownership, "Pi native root")
}

pub fn model_identity(path: &Path) -> Checked<Option<Identity>> {
    fs::file_identity(path).io_err(NativeModelsFormat, MODELS)
}

pub struct ModelChange {
    dir: Option<Dir>,
    pub original: Option<Vec<u8>>,
    original_id: Option<Identity>,
    pub bytes: Vec<u8>,
}

impl ModelChange {
    pub fn publish(self, token: &str, record: impl FnOnce(Identity) -> Checked<()>) -> Checked<()> {
        let dir = self
            .dir
            .as_ref()
            .or_fail(Ownership, "Pi native root is missing. Reapply the Profile.")?;
        let stage = dir.entry(format!(".pryce-{token}-models.json"));
        let path = dir.entry(MODELS);
        fs::write_new(&stage, &self.bytes)
            .and_then(|()| dir.sync())
            .io_err(NativeModelsFormat, "cannot stage models.json")?;
        let id =
            model_identity(&stage)?.or_fail(NativeModelsFormat, "staged models.json is missing")?;
        record(id)?;
        let read = |path: &Path| fs::read(path).io_err(NativeModelsFormat, MODELS);
        if model_identity(&path)? != self.original_id
            || read(&path)? != self.original
            || model_identity(&stage)? != Some(id)
            || read(&stage)?.as_deref() != Some(self.bytes.as_slice())
        {
            return NativeReceipt.fail(
                "models.json changed during publication. Preserve models.json and any staged Pi model files, then inspect the Profile state with 'pryce show'.",
            );
        }
        let op = if self.original_id.is_some() {
            std::fs::rename
        } else {
            fs::publish_file
        };
        op(&stage, &path)
            .and_then(|()| dir.sync())
            .io_err(NativeModelsFormat, "cannot publish models.json")
    }
}

fn providers(file: &mut JsonMap) -> Checked<&mut JsonMap> {
    let message = "invalid providers in models.json. Repair the native Pi JSON file.";
    file.entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .or_fail(NativeModelsFormat, message)
}

pub fn diff(
    root: &Path,
    before: &Plan,
    after: &Plan,
    repair: bool,
) -> Checked<Option<ModelChange>> {
    let (rows_before, rows_after) = (rows(before)?, rows(after)?);
    let ids: BTreeSet<_> = rows_before.keys().chain(rows_after.keys()).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let dir = model_dir(root)?;
    let (original_id, original, mut file) = match &dir {
        Some(dir) => {
            let id = model_identity(&dir.entry(MODELS))?;
            let (bytes, file) = json_file(dir, MODELS, NativeModelsFormat)?;
            (id, bytes, file)
        }
        None => (None, None, JsonMap::new()),
    };
    let rows = providers(&mut file)?;
    let path = root.join(MODELS);
    let profile = root
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("<profile>");
    let recover = format!(
        "Run 'pryce clean {profile}' and then 'pryce apply {profile}' with the owning configuration and data directories."
    );
    let mut changed = false;
    for provider in ids {
        if let (Some(previous), Some(next)) =
            (before.owners.get(provider), after.owners.get(provider))
            && previous != next
        {
            return NativeBinding.fail(format!(
                "Pi provider {provider} already belongs to another binding. Choose a new custom provider ID."
            ));
        }
        if rows
            .keys()
            .any(|key| key != provider && key.eq_ignore_ascii_case(provider))
        {
            return NativeCaseConflict.fail(format!(
                "Pi provider case conflict: {path:?} has an ID that differs only by case from Pi provider {provider}. Back up the conflicting row and give it a distinct ID, or choose an unused ID for a new binding."
            ));
        }
        let (current, expected, desired) = (
            rows.get(provider),
            rows_before.get(provider),
            rows_after.get(provider),
        );
        if current != expected && !(repair && current.is_none() && expected.is_some()) {
            return match (current, expected) {
                (None, Some(_)) => NativeMissingRow.fail(format!(
                    "missing managed Pi row: {path:?} is missing managed Pi provider {provider}. {recover}"
                )),
                (Some(_), Some(_)) => NativeEditedRow.fail(format!(
                    "changed managed Pi row: {path:?} has a changed managed Pi provider {provider}. Back up the edited row and move it out of providers. {recover}"
                )),
                _ => NativeBinding.fail(format!(
                    "Pi provider conflict: {path:?} has an unowned Pi provider {provider}. Keep your user row and choose an unused provider ID."
                )),
            };
        }
        if current != desired {
            changed = true;
            if let Some(value) = desired {
                rows.insert(provider.clone(), value.clone());
            } else {
                rows.remove(provider);
            }
        }
    }
    if !changed {
        return Ok(None);
    }
    let bytes = serde_json::to_vec_pretty(&file)
        .ok()
        .or_fail(NativeModelsFormat, "cannot encode Pi models.json")?;
    if bytes.len() as u64 > FILE_LIMIT {
        return NativeCapacity.fail("the updated models.json would exceed 256 KiB");
    }
    Ok(Some(ModelChange {
        dir,
        original,
        original_id,
        bytes,
    }))
}

pub fn staged(root: &Path, token: &str, receipt: Identity) -> Checked<Option<(Dir, PathBuf)>> {
    let message = "cannot establish which managed Pi rows were published to models.json. Preserve the native files and restore the recorded publication or use a separate Profile.";
    let dir = model_dir(root)?.or_fail(NativeReceipt, message)?;
    let path = dir.entry(format!(".pryce-{token}-models.json"));
    let staged_id = fs::file_identity(&path).io_err(NativeReceipt, "staged models.json")?;
    match (staged_id, model_identity(&dir.entry(MODELS))?) {
        (Some(id), live) if id == receipt && live != Some(id) => Ok(Some((dir, path))),
        (None, Some(id)) if id == receipt => Ok(None),
        _ => NativeReceipt.fail(message),
    }
}

pub fn pending_plan<'a>(
    root: &Path,
    token: &str,
    receipt: Identity,
    plans: (&'a Plan, &'a Plan),
) -> Checked<&'a Plan> {
    let (expected, alternate) = if staged(root, token, receipt)?.is_some() {
        plans
    } else {
        (plans.1, plans.0)
    };
    // Validate a whole generation, including rows introduced or removed by the other plan.
    diff(root, expected, alternate, true)?;
    Ok(expected)
}

pub fn absent(root: &Path, before: &Plan) -> Checked<Vec<String>> {
    let expected = rows(before)?;
    if expected.is_empty() {
        return Ok(Vec::new());
    }
    let mut models = match model_dir(root)? {
        Some(dir) => json_file(&dir, MODELS, NativeModelsFormat)?.1,
        None => JsonMap::new(),
    };
    let providers = providers(&mut models)?;
    // A case variant is occupied and still needs the ownership check.
    Ok(expected
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| !providers.keys().any(|key| key.eq_ignore_ascii_case(id)))
        .collect())
}

pub fn prepare(
    command: &mut Command,
    args: &[OsString],
    (config, root): (&Path, &Path),
    plan: &Plan,
    selected: Option<&str>,
) -> Result<()> {
    let selected = selected.or(plan.model.as_deref());
    for arg in args.iter().take_while(|arg| *arg != "--") {
        let raw = arg.as_encoded_bytes();
        let flag = raw.split(|&byte| byte == b'=').next().unwrap_or_default();
        let conflict = matches!(
            flag,
            b"--provider" | b"--model" | b"--models" | b"--api-key"
        );
        if flag == b"--agent-dir" || (selected.is_some() && conflict) {
            let option = std::str::from_utf8(flag).unwrap();
            return Err(format!(
                "caller option {option} conflicts with the published Pi Profile. Remove this option."
            ));
        }
    }
    check_auth(root, plan)
        .and_then(|()| diff(root, plan, plan, false))
        .map_err(|e| e.detail)?;
    let included = |name: &str| plan.models.iter().any(|(_, model)| model.account == name);
    let keys = resolve::keys(config, &plan.accounts, included)?;
    for (name, _) in env::vars_os() {
        if name.as_encoded_bytes().starts_with(INTERNAL_KEY.as_bytes()) {
            command.env_remove(name);
        }
    }
    for (key, value) in &plan.env {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    for (name, account) in &plan.accounts {
        if let Some(source) = &account.key_env {
            command.env_remove(source);
        }
        if account.mode != Mode::Native && included(name) {
            let key = keys.get(name.as_str()).ok_or_else(|| {
                format!("published account {name} has no credential. Restore its source or reapply the Profile to omit optional routes.")
            })?;
            command.env(key_name(&account.provider), key);
        }
    }
    if let Some(alias) = selected {
        let (model, account) = plan.route(alias)?;
        command.args(["--provider", &account.provider, "--model", &model.id]);
    }
    Ok(())
}

pub fn asset_args(
    command: &mut Command,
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
        if let Some(ids) = overlay
            .and_then(|selection| selection.get(kind))
            .or_else(|| base.get(kind))
        {
            if let Some(disable) = disable {
                command.arg(disable);
            }
            for id in ids {
                command.arg(flag).arg(dir.join(assets::relative(kind, id)?));
            }
        }
    }
    Ok(())
}
