mod diagnostics;
mod recovery;

use crate::report::{Checked, Failure, Reason, Report};
pub use diagnostics::diagnose;
use recovery::{SnapshotRef, Transaction};

use crate::{
    Result, assets,
    config::{self, Action, Command},
    fs::{self, Contents, Dir, Identity},
    pi,
    project::{self, Overlay, Registration},
    proxy::{self, Proxies},
    resolve::{self, Plan},
    tools, valid_name,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process,
};

const VERSION: u32 = 1;
const OWNER: &str = "owner.json";
const ASSET: &str = "compiled asset";
const RECOVER: &str = "Run 'pryce clean <profile>' and then 'pryce apply <profile>' with the owning config directory.";
const RECOVER_OWNER: &str = "Restore the matching ownership record or apply with a different Profile name or data directory.";

fn empty_plan(plan: &Plan) -> bool {
    *plan == Plan::default()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    version: u32,
    profile: String,
    host: String,
    config_dir: PathBuf,
    data_dir: PathBuf,
    tools_dir: PathBuf,
    bin_dir: PathBuf,
    executable: PathBuf,
    root: PathBuf,
    launcher: PathBuf,
    pryce: PathBuf,
    #[serde(default, skip_serializing_if = "empty_plan")]
    plan: Plan,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<String>,
    #[serde(default, skip_serializing_if = "project::Index::is_empty")]
    projects: project::Index,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Locator {
    version: u32,
    profile: String,
    spec: PathBuf,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Idle,
    Publishing,
    Published,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OutputIds {
    spec: Option<Identity>,
    launcher: Option<Identity>,
    locator: Option<Identity>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AssetFile {
    text: String,
    id: Option<Identity>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AssetGeneration {
    token: String,
    files: BTreeMap<String, AssetFile>,
}

impl AssetGeneration {
    fn matches(&self, files: &assets::Files) -> bool {
        self.files.len() == files.len()
            && files
                .iter()
                .all(|(path, text)| self.files.get(path).is_some_and(|file| file.text == *text))
    }

    fn outputs(&self, spec: &Spec) -> impl Iterator<Item = (Output, String)> {
        let dir = spec.asset_dir(&self.token);
        self.files
            .iter()
            .enumerate()
            .map(move |(index, (path, file))| {
                (
                    Output {
                        label: ASSET,
                        path: dir.join(path),
                        expected: Expected::File(file.text.as_bytes().to_vec()),
                        id: file.id,
                    },
                    format!("{}-{index}", self.token),
                )
            })
    }

    fn clean(&self, spec: &Spec, dry_run: bool) -> (Vec<String>, bool) {
        let mut matched = false;
        let issues = self
            .outputs(spec)
            .filter_map(
                |(output, token)| match output.remove(None, &token, dry_run, false) {
                    Ok(removal) => {
                        matched |= removal.matched;
                        removal.conflict.map(|path| {
                            format!(
                                "compiled asset at {path:?} conflicts with its ownership record"
                            )
                        })
                    }
                    Err(error) => Some(format!(
                        "cannot clean compiled asset at {:?}: {error}",
                        output.path
                    )),
                },
            )
            .collect();
        (issues, matched)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    version: u32,
    config_dir: PathBuf,
    profile: String,
    host: String,
    state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backup: Option<SnapshotRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retired: Option<SnapshotRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transaction: Option<Transaction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bindings: BTreeMap<String, (String, resolve::Account)>,
    expected: Spec,
    root_id: Option<Identity>,
    outputs: OutputIds,
    publication: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prior_spec: Option<(Spec, Option<Identity>)>,
    // The old plan remains authoritative until the native replacement has a receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_before: Option<Plan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_stage: Option<Identity>,
    // Oldest first. A third generation stays registered until pruning succeeds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    assets: Vec<AssetGeneration>,
}

fn owner_dir(data: &Path, name: &str) -> PathBuf {
    data.join("profiles").join(name)
}

fn spec_path(data: &Path, name: &str) -> PathBuf {
    data.join("compiled/profiles")
        .join(name)
        .join("launch.json")
}

fn reserved_tree(data: &Path, path: &Path) -> Option<PathBuf> {
    ["roots", "compiled", "profiles"]
        .into_iter()
        .map(|name| data.join(name))
        .find(|tree| path.starts_with(tree))
}

fn locator_name(name: &str) -> String {
    format!(".{name}.pryce.json")
}

fn open_dir(path: &Path, create: bool, label: &str) -> Result<Option<Dir>> {
    Dir::open(path, create).map_err(|e| fs::error(label, e))
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("managed path has a parent")
}

fn entry(dir: &Dir, path: &Path) -> PathBuf {
    dir.entry(path.file_name().expect("managed path has a file name"))
}

fn record<T: DeserializeOwned>(dir: &Dir, name: &str, label: &str) -> Result<Option<T>> {
    let bytes = fs::read(&dir.entry(name)).map_err(|e| fs::error(label, e))?;
    bytes
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| format!("invalid {label}")))
        .transpose()
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|_| {
        "cannot encode managed paths. Use UTF-8 paths for Pryce configuration and tools.".to_owned()
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

impl Spec {
    fn load(
        config_dir: &Path,
        profile: &str,
        pryce: PathBuf,
    ) -> Checked<(Self, config::Layers, bool)> {
        let layers = config::layers(config_dir, profile)?;
        let (spec, explicit) = Self::from_paths(
            config_dir,
            profile,
            pryce,
            config::paths(config_dir, &layers.1)?,
        )?;
        Ok((spec, layers, explicit))
    }

    fn from_paths(
        config_dir: &Path,
        profile: &str,
        pryce: PathBuf,
        paths: config::Paths,
    ) -> Checked<(Self, bool)> {
        let spec = Self {
            version: VERSION,
            host: "pi".into(),
            root: paths.data.join("roots").join(profile),
            launcher: paths.bin.join(profile),
            profile: profile.to_owned(),
            config_dir: config_dir.to_owned(),
            data_dir: paths.data,
            tools_dir: paths.tools,
            bin_dir: paths.bin,
            executable: paths.pi,
            pryce,
            plan: Plan::default(),
            generation: None,
            projects: project::Index::new(),
        };
        spec.validate(&spec.data_dir, profile, true)?;
        Ok((spec, paths.explicit_pi))
    }

    fn spec_path(&self) -> PathBuf {
        spec_path(&self.data_dir, &self.profile)
    }

    fn asset_dir(&self, token: &str) -> PathBuf {
        self.data_dir
            .join("compiled/assets")
            .join(&self.profile)
            .join(token)
    }

    fn check_asset_dir(&self, dir: &Path, from_config: bool) -> Checked<()> {
        if let Some(path) = [
            self.config_dir.join("assets"),
            self.config_dir.join("playbooks"),
            self.tools_dir.join("pi"),
            self.executable.clone(),
        ]
        .into_iter()
        .chain(std::fs::canonicalize(&self.executable).ok())
        .find(|path| dir.starts_with(path) || path.starts_with(dir))
        {
            let reason = if from_config {
                Reason::ConfigPath
            } else {
                Reason::Ownership
            };
            return Err(reason.err(format!(
                "compiled asset path conflict at {dir:?}: overlaps {path:?}. Set separate data, tool and asset source paths."
            )));
        }
        Ok(())
    }

    fn validate_assets(&self, generation: &AssetGeneration, from_config: bool) -> Checked<()> {
        if !fs::valid_token(&generation.token)
            || generation
                .files
                .keys()
                .any(|path| !assets::valid_path(path))
        {
            return Err(
                Reason::Ownership.err(format!("invalid compiled asset paths. {RECOVER_OWNER}"))
            );
        }
        if generation.files.is_empty() {
            return Ok(());
        }
        self.check_asset_dir(&self.asset_dir(&generation.token), from_config)
    }

    fn command_prefix(&self) -> String {
        format!(
            "PRYCE_DATA_DIR={} {} --config-dir {}",
            shell_quote(&self.data_dir),
            shell_quote(&self.pryce),
            shell_quote(&self.config_dir),
        )
    }

    fn native_error(&self, error: String) -> String {
        format!("{error}\nProfile command prefix: {}", self.command_prefix())
    }

    fn locator(&self) -> Locator {
        Locator {
            version: VERSION,
            profile: self.profile.clone(),
            spec: self.spec_path(),
        }
    }

    fn validate(&self, data: &Path, name: &str, from_config: bool) -> Checked<()> {
        let path_reason = if from_config {
            Reason::ConfigPath
        } else {
            Reason::Ownership
        };
        if self.version != VERSION {
            return Err(
                Reason::Ownership.err(format!("unsupported launch spec version. {RECOVER}"))
            );
        }
        if self.profile != name
            || self.host != "pi"
            || self.data_dir != data
            || self.root != data.join("roots").join(name)
            || self.launcher != self.bin_dir.join(name)
            || self.pryce == self.launcher
            || [
                &self.config_dir,
                &self.data_dir,
                &self.tools_dir,
                &self.bin_dir,
                &self.executable,
                &self.pryce,
            ]
            .iter()
            .any(|path| !fs::absolute(path))
        {
            return Err(path_reason.err(format!(
                "launch spec paths or Profile identity do not match. {RECOVER}"
            )));
        }
        if reserved_tree(data, &self.launcher).is_some() {
            return Err(path_reason
                .err("launcher path overlaps Pryce state. Set bin_dir to a separate directory."));
        }
        if self.config_dir.starts_with(data.join("roots")) {
            return Err(path_reason.err(
                "config directory overlaps native roots. Choose a separate config directory.",
            ));
        }
        if self
            .generation
            .as_deref()
            .is_some_and(|value| !fs::valid_token(value))
            || self.projects.iter().any(|(id, project)| {
                !fs::absolute(&project.root) || *id != project::id(&project.root)
            })
        {
            return Err(Reason::Ownership.err(format!(
                "invalid compiled project index or base generation. {RECOVER}"
            )));
        }
        Ok(())
    }

    fn same_paths(&self, other: &Self) -> bool {
        self.bin_dir == other.bin_dir
            && self.tools_dir == other.tools_dir
            && self.executable == other.executable
            && self.pryce == other.pryce
    }

    fn check_install_paths(&self) -> Checked<()> {
        let tool = self.tools_dir.join("pi");
        if let Some(tree) = reserved_tree(&self.data_dir, &tool) {
            return Err(Reason::InstallConflict.err(format!(
                "Pi installation path conflict at {tool:?}: overlaps Pryce state at {tree:?}. Set tools_dir outside this directory."
            )));
        }
        let current = tool.join("current");
        let ownership = owner_dir(&self.data_dir, &self.profile).join(OWNER);
        let locator = self.bin_dir.join(locator_name(&self.profile));
        let spec_path = self.spec_path();
        let directories = [&self.config_dir, &self.data_dir, &self.bin_dir];
        let outputs = [&spec_path, &self.launcher, &locator, &ownership];
        let conflict = directories
            .into_iter()
            .find(|dir| dir.starts_with(&current))
            .or_else(|| {
                outputs
                    .into_iter()
                    .find(|path| tool.starts_with(path) || path.starts_with(&current))
            });
        if let Some(path) = conflict {
            return Err(Reason::InstallConflict.err(format!(
                "Pi installation path conflict at {tool:?} or {current:?}: overlaps {path:?}. Set tools_dir or bin_dir to keep the paths separate."
            )));
        }
        Ok(())
    }

    fn report_outputs(&self, report: &mut Report, human_paths: bool) {
        let locator = self.bin_dir.join(locator_name(&self.profile));
        let launch_spec = self.spec_path();
        report.set("launcher_path", &self.launcher);
        report.set("locator_path", &locator);
        report.set("spec_path", &launch_spec);
        if human_paths {
            report.line(format_args!(
                "Launcher: {:?}\nLocator: {locator:?}\nLaunch spec: {launch_spec:?}",
                self.launcher
            ));
        }
    }

    fn installation(&self, layers: &config::Layers) -> Checked<Option<(Proxies, Option<String>)>> {
        if !tools::preflight(&self.tools_dir, &self.executable)? {
            return Ok(None);
        }
        resolve::install_policy(layers).map(Some)
    }

    fn launch_output(&self, id: Option<Identity>) -> Checked<Output> {
        Ok(Output {
            label: "launch spec",
            path: self.spec_path(),
            expected: Expected::File(json(self).map_err(|e| Reason::OperationFailed.err(e))?),
            id,
        })
    }

    fn overlay_output(&self, id: &str) -> Checked<Option<Output>> {
        self.projects
            .get(id)
            .map(|project| {
                Ok(Output {
                    label: "project overlay",
                    path: project::path(&self.data_dir, id, &self.profile),
                    expected: Expected::File(
                        json(&project.overlay).map_err(|e| Reason::OperationFailed.err(e))?,
                    ),
                    id: project.receipt,
                })
            })
            .transpose()
    }

    fn project_output(&self, id: &str) -> Checked<Output> {
        Ok(self.overlay_output(id)?.unwrap_or_else(|| Output {
            label: "project overlay",
            path: project::path(&self.data_dir, id, &self.profile),
            expected: Expected::File(Vec::new()),
            id: None,
        }))
    }

    fn outputs(&self, ids: OutputIds) -> Checked<[Output; 3]> {
        Ok([
            self.launch_output(ids.spec)?,
            Output {
                label: "launcher",
                path: self.launcher.clone(),
                expected: Expected::Link(self.pryce.clone()),
                id: ids.launcher,
            },
            Output {
                label: "locator",
                path: self.bin_dir.join(locator_name(&self.profile)),
                expected: Expected::File(
                    json(&self.locator()).map_err(|e| Reason::OperationFailed.err(e))?,
                ),
                id: ids.locator,
            },
        ])
    }
}

impl Owner {
    fn read(dir: &Dir, data: &Path, name: &str, config: Option<&Path>) -> Checked<Option<Self>> {
        let owner: Option<Self> = record(dir, OWNER, "ownership record")
            .map_err(|error| Reason::Ownership.err(format!("{error}. {RECOVER_OWNER}")))?;
        let Some(owner) = owner else { return Ok(None) };
        owner.validate(data, name, config)?;
        Ok(Some(owner))
    }

    fn validate(&self, data: &Path, name: &str, config: Option<&Path>) -> Checked<()> {
        let owner = self;
        if !matches!(owner.version, VERSION | recovery::OWNER_VERSION) {
            return Err(Reason::Ownership.err("unsupported ownership record version. Use the Pryce version that created the record."));
        }
        if owner.profile != name
            || owner.host != "pi"
            || owner.expected.config_dir != owner.config_dir
        {
            return Err(Reason::Ownership.err(format!(
                "ownership record does not match the Profile. {RECOVER_OWNER}"
            )));
        }
        if config.is_some_and(|config| config != owner.config_dir) {
            return Err(Reason::Ownership.err("Profile is owned by another config directory. Choose a different Profile name or data directory."));
        }
        owner.expected.validate(data, name, false)?;
        if let Some((prior, _)) = &owner.prior_spec {
            prior.validate(data, name, false)?;
            if owner.state != State::Publishing
                || prior.config_dir != owner.config_dir
                || !prior.same_paths(&owner.expected)
            {
                return Err(Reason::Ownership.err(format!(
                    "invalid previous launch spec in ownership record. {RECOVER_OWNER}"
                )));
            }
        }
        if !fs::valid_token(&owner.publication) {
            return Err(Reason::Ownership.err("invalid publication identifier in ownership record"));
        }
        if (owner.version == VERSION
            && owner.native_stage.is_some()
            && owner.native_before.is_none())
            || (owner.state == State::Published
                && (owner.native_before.is_some() || owner.native_stage.is_some()))
        {
            return Err(Reason::Ownership.err(format!(
                "invalid pending Pi publication in ownership record. {RECOVER_OWNER}"
            )));
        }
        if owner.assets.len() > 3
            || (owner.state == State::Published
                && !owner.expected.plan.assets.is_empty()
                && owner.assets.is_empty())
        {
            return Err(
                Reason::Ownership.err(format!("invalid compiled asset registry. {RECOVER_OWNER}"))
            );
        }
        for (index, generation) in owner.assets.iter().enumerate() {
            owner.expected.validate_assets(generation, false)?;
            if owner.assets[..index]
                .iter()
                .any(|old| old.token == generation.token)
            {
                return Err(Reason::Ownership.err(format!(
                    "duplicate compiled asset generation. {RECOVER_OWNER}"
                )));
            }
        }
        owner.validate_protocol()?;
        Ok(())
    }

    fn registered_projects(&self) -> impl Iterator<Item = (&String, &Registration)> {
        let projects = &self.expected.projects;
        projects.iter().chain(
            self.prior_spec
                .iter()
                .flat_map(|(prior, _)| &prior.projects)
                .filter(|(id, _)| !projects.contains_key(*id)),
        )
    }

    fn expired_assets(&self) -> Option<&AssetGeneration> {
        (self.assets.len() > 2).then(|| &self.assets[0])
    }

    fn native_plan(&self) -> Checked<&Plan> {
        match (&self.native_before, self.native_stage) {
            (Some(before), Some(id)) => pi::pending_plan(
                &self.expected.root,
                &self.publication,
                id,
                before,
                &self.expected.plan,
            )
            .map_err(|failure| failure.with_detail(|error| self.expected.native_error(error))),
            (Some(before), None) => Ok(before),
            _ => Ok(&self.expected.plan),
        }
    }

    fn finish_clean(&mut self) {
        self.state = State::Idle;
        self.backup = None;
        self.retired = None;
        self.transaction = None;
        self.prior_spec = None;
        self.expected.projects.clear();
        self.assets.clear();
        if self.native_stage.is_none()
            && let Some(before) = self.native_before.take()
        {
            self.expected.plan = before;
        }
    }

    fn write(&self, dir: &Dir, new: bool) -> Checked<()> {
        let bytes = recovery::owner_bytes(self)?;
        fs::write_atomic(dir, OWNER, &bytes, new).map_err(|error| {
            // A rename may have succeeded before the directory sync failed.
            if fs::read(&dir.entry(OWNER)).is_ok_and(|live| live.as_deref() == Some(&bytes)) {
                let _ = dir.sync();
            }
            Reason::OperationFailed.io("cannot record Profile ownership", error)
        })
    }
}

fn lock(data: &Path, name: &str, create: bool, exclusive: bool) -> Checked<Option<Dir>> {
    let dir = open_dir(
        &owner_dir(data, name),
        create,
        "cannot open Profile lock directory",
    )
    .map_err(|e| Reason::OperationFailed.err(e))?;
    if let Some(dir) = &dir {
        dir.lock(exclusive)
            .map_err(|e| Reason::OperationFailed.io("cannot lock Profile", e))?;
    }
    Ok(dir)
}

fn locked_owner(
    config: &Path,
    data: &Path,
    name: &str,
    exclusive: bool,
) -> Checked<Option<(Dir, Owner)>> {
    let Some(dir) = lock(data, name, false, exclusive)? else {
        return Ok(None);
    };
    let owner = Owner::read(&dir, data, name, Some(config))?;
    Ok(owner.map(|owner| (dir, owner)))
}

fn owner(dir: Option<&Dir>, spec: &Spec) -> Checked<Option<Owner>> {
    match dir {
        Some(dir) => Owner::read(dir, &spec.data_dir, &spec.profile, Some(&spec.config_dir)),
        None => Ok(None),
    }
}

enum Expected {
    File(Vec<u8>),
    Link(PathBuf),
}

struct Output {
    label: &'static str,
    path: PathBuf,
    expected: Expected,
    id: Option<Identity>,
}

#[derive(PartialEq)]
enum Found {
    Absent,
    Matching,
    Replaced,
}

#[derive(Default)]
struct Removal {
    matched: bool,
    conflict: Option<PathBuf>,
}

impl Output {
    fn overlay_failure(&self, reason: Reason, error: Option<String>) -> Failure {
        let head = format!(
            "project overlay at {:?} conflicts with its ownership record. {}",
            self.path,
            reason.remedy()
        );
        reason.err(error.map_or_else(|| head.clone(), |e| format!("{e}. {head}")))
    }

    fn overlay_conflict(&self, error: Option<String>) -> String {
        self.overlay_failure(Reason::ProjectOverlayConflict, error)
            .detail
    }

    fn contents(&self) -> Contents<'_> {
        match &self.expected {
            Expected::File(bytes) => Contents::File(bytes),
            Expected::Link(target) => Contents::Link(target),
        }
    }

    fn check(&self) -> Result<Found> {
        let Some(dir) = open_dir(parent(&self.path), false, self.label)? else {
            return Ok(Found::Absent);
        };
        self.check_at(&entry(&dir, &self.path), false)
            .map_err(|e| fs::error(self.label, e))
    }

    fn check_overlay(&self) -> Checked<bool> {
        let reason = if self.id.is_some() {
            Reason::ProjectOverlayConflict
        } else {
            Reason::ProjectOverlayAbsent
        };
        match self.check() {
            Ok(Found::Matching) => Ok(false),
            Ok(Found::Absent) => Ok(true),
            Ok(Found::Replaced) => Err(self.overlay_failure(reason, None)),
            Err(error) => Err(self.overlay_failure(reason, Some(error))),
        }
    }

    fn check_at(&self, path: &Path, staged: bool) -> io::Result<Found> {
        let Some(metadata) = fs::optional(std::fs::symlink_metadata(path))? else {
            return Ok(Found::Absent);
        };
        // Legacy outputs reserve the unique staging name before a receipt can exist.
        // Asset cleanup requires a receipt even for a staging file.
        let owned = self.id == Some(Identity::from(&metadata))
            || (staged && self.id.is_none() && self.label != ASSET);
        if owned && self.contents().matches(path, &metadata)? {
            Ok(Found::Matching)
        } else {
            Ok(Found::Replaced)
        }
    }

    fn stage_name(&self, token: &str) -> String {
        format!(".pryce-{token}-{}", self.label.replace(' ', "-"))
    }

    fn remove(
        &self,
        prior: Option<&Self>,
        token: &str,
        dry_run: bool,
        legacy: bool,
    ) -> Result<Removal> {
        let mut result = Removal::default();
        let Some(dir) = open_dir(parent(&self.path), false, self.label)? else {
            return Ok(result);
        };
        let stage = self.path.with_file_name(self.stage_name(token));
        for (target, staged) in [(&self.path, false), (&stage, true)] {
            let path = entry(&dir, target);
            let error = |e| fs::error(&format!("{} at {target:?}", self.label), e);
            let mut found = self.check_at(&path, legacy && staged).map_err(error)?;
            if found == Found::Replaced
                && !staged
                && let Some(prior) = prior
            {
                found = prior.check_at(&path, false).map_err(error)?;
            }
            match found {
                Found::Matching => {
                    result.matched = true;
                    if !dry_run {
                        std::fs::remove_file(path)
                            .and_then(|()| dir.sync())
                            .map_err(error)?;
                    }
                }
                Found::Replaced => {
                    result.conflict.get_or_insert_with(|| target.clone());
                }
                Found::Absent => {}
            }
        }
        Ok(result)
    }
}

struct Staged<'a> {
    dir: Dir,
    name: String,
    id: Identity,
    contents: Contents<'a>,
    remove_on_drop: bool,
}

impl<'a> Staged<'a> {
    fn new(dir: Dir, name: String, contents: Contents<'a>) -> io::Result<Self> {
        let id = contents.create(&dir.entry(&name))?;
        let staged = Self {
            dir,
            name,
            id,
            contents,
            remove_on_drop: true,
        };
        staged.dir.sync()?;
        Ok(staged)
    }

    fn unchanged(&self, path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| {
            Identity::from(&metadata) == self.id
                && self.contents.matches(path, &metadata).unwrap_or(false)
        })
    }

    fn rename(&self, path: &Path) -> io::Result<()> {
        let source = self.dir.entry(&self.name);
        if !self.unchanged(&source) {
            return Err(io::Error::other("staged output changed during publication"));
        }
        fs::publish_file(&source, &entry(&self.dir, path))
    }

    fn publish(&self, path: &Path) -> io::Result<()> {
        self.rename(path)?;
        self.dir.sync()
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        let path = self.dir.entry(&self.name);
        if self.remove_on_drop && self.unchanged(&path) {
            let _ = if matches!(self.contents, Contents::Directory) {
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            };
        }
    }
}

fn root_identity(path: &Path) -> Checked<Option<Identity>> {
    let Some(dir) = open_dir(path, false, "cannot inspect native root")
        .map_err(|e| Reason::Ownership.err(e))?
    else {
        return Ok(None);
    };
    let metadata = std::fs::metadata(dir.entry("."))
        .map_err(|e| Reason::Ownership.io("cannot inspect native root", e))?;
    Ok(Some(Identity::from(&metadata)))
}

fn inspect(spec: &Spec, owner: Option<&Owner>) -> Checked<bool> {
    let root = root_identity(&spec.root)?;
    if root.is_some() && root != owner.and_then(|owner| owner.root_id) {
        return Err(Reason::Ownership.err(
            "native root already exists outside this ownership record. Choose a separate Profile name or data directory.",
        ));
    }
    if let Some(owner) = owner {
        match owner.state {
            State::Publishing => {
                return Err(Reason::PublicationIncomplete.err(owner.incomplete()));
            }
            State::Published if !owner.expected.same_paths(spec) => {
                return Err(Reason::PublicationMoved.err(format!(
                    "published Profile configuration changed. {RECOVER}"
                )));
            }
            _ => {}
        }
    }
    let published = owner.is_some_and(|owner| owner.state == State::Published);
    if published && root.is_none() {
        return Err(
            Reason::PublicationDamaged.err(format!("published native root is missing. {RECOVER}"))
        );
    }
    let (expected, ids) = owner
        .filter(|_| published)
        .map_or((spec, OutputIds::default()), |owner| {
            (&owner.expected, owner.outputs)
        });
    for output in expected.outputs(ids)? {
        match output
            .check()
            .map_err(|error| Reason::OutputPathUnreadable.err(error))?
        {
            Found::Matching if published => {}
            Found::Absent if !published => {}
            Found::Absent => {
                return Err(Reason::PublicationDamaged
                    .err(format!("published {} is missing. {RECOVER}", output.label)));
            }
            _ if published => {
                return Err(Reason::PublicationDamaged.err(format!(
                    "published {} does not match ownership. {RECOVER}",
                    output.label
                )));
            }
            _ => {
                return Err(Reason::OccupiedOutput.err(format!(
                    "{} conflicts with an existing file or symlink. Move the conflicting entry before applying.",
                    output.label
                )));
            }
        }
    }
    if let Some(generation) = owner.and_then(|owner| owner.assets.last()) {
        for (output, _) in generation.outputs(expected) {
            if output.check() != Ok(Found::Matching) {
                return Err(Reason::PublicationDamaged.err(format!(
                    "compiled asset at {:?} is missing, replaced or unreadable. {RECOVER}",
                    output.path
                )));
            }
        }
    }
    Ok(published)
}

fn stage<'a>(output: &'a Output, token: &str) -> Checked<Staged<'a>> {
    let dir = open_dir(parent(&output.path), true, output.label)
        .map_err(|e| Reason::OutputPathUnreadable.err(e))?
        .expect("created output directory");
    Staged::new(dir, output.stage_name(token), output.contents())
        .map_err(|e| Reason::OperationFailed.io(output.label, e))
}

fn clean_outputs(owner: &Owner, dry_run: bool) -> Checked<(Vec<String>, bool, bool)> {
    let mut issues = Vec::new();
    let mut incomplete = false;
    let mut matched = false;
    let mut remove = |output: Output, prior: Option<Output>| {
        let result = output.remove(
            prior.as_ref(),
            &owner.publication,
            dry_run,
            owner.version == VERSION,
        );
        let message = match result {
            Err(error) => {
                incomplete = true;
                if output.label == "project overlay" {
                    output.overlay_conflict(Some(error))
                } else {
                    error
                }
            }
            Ok(result) => {
                matched |= result.matched;
                if result.conflict.is_none() {
                    return;
                }
                if output.label == "project overlay" {
                    incomplete = true;
                    output.overlay_conflict(None)
                } else {
                    format!(
                        "skipped replaced {}. Move the conflicting entry before applying.",
                        output.label
                    )
                }
            }
        };
        if output.label == "project overlay" {
            issues.push(format!(
                "{message} Run: {} clean {}",
                owner.expected.command_prefix(),
                owner.profile
            ));
        } else {
            issues.push(message);
        }
    };
    let [spec, launcher, locator] = owner.expected.outputs(owner.outputs)?;
    let prior = owner.prior_spec.as_ref();
    remove(
        spec,
        prior
            .map(|(spec, id)| spec.launch_output(*id))
            .transpose()?,
    );
    remove(launcher, None);
    remove(locator, None);
    for (id, _) in owner.registered_projects() {
        let current = owner.expected.overlay_output(id)?;
        let old = prior
            .map(|(spec, _)| spec.overlay_output(id))
            .transpose()?
            .flatten();
        match current {
            Some(output) => remove(output, old),
            None => remove(old.expect("previous overlay"), None),
        }
    }
    for generation in &owner.assets {
        let (conflicts, found) = generation.clean(&owner.expected, dry_run);
        matched |= found;
        incomplete |= !conflicts.is_empty();
        issues.extend(conflicts.into_iter().map(|issue| {
            format!(
                "{issue}. Move the conflicting entry aside, then run {} clean {}.",
                owner.expected.command_prefix(),
                owner.profile
            )
        }));
    }
    Ok((issues, incomplete, matched))
}

fn clean(config: &Path, command: &Command, report: &mut Report) -> Checked<()> {
    let data = config::clean_data(config)?;
    let Some((dir, mut owner)) = locked_owner(config, &data, &command.name, !command.dry_run)?
        .filter(|(_, owner)| owner.state != State::Idle)
    else {
        report.line("No registered Profile outputs to clean.");
        return Ok(());
    };
    if let Some(path) = &command.project {
        return recovery::unregister(&dir, owner, path, command.dry_run, report);
    }
    let preview = clean_outputs(&owner, true)?;
    report.set(
        "asset_paths",
        owner
            .assets
            .iter()
            .map(|asset| owner.expected.asset_dir(&asset.token))
            .collect::<Vec<_>>(),
    );
    if owner.state == State::Published && !preview.2 {
        if !preview.0.is_empty() {
            report.problem(Reason::CleanupFailed, &preview.0.join("\npryce: "));
            return Err(Failure::reported());
        }
        if root_identity(&owner.expected.root)?.is_some_and(|id| Some(id) != owner.root_id) {
            return Err(Reason::Ownership.err("native root conflicts with Profile ownership"));
        }
    }
    recovery::clean_intent(&dir, &mut owner, command.dry_run)?;
    let spec = &owner.expected;
    if command.dry_run {
        report.line("Would clean matching registered outputs.");
        if !preview.2 {
            report.line("Would unregister projects and revoke recovery eligibility. Native state is preserved.");
        }
        if owner.backup.is_some() {
            report.set("recovery", "would_revoke");
        }
    } else {
        report.set("cleanup", "pending");
    }
    spec.report_outputs(report, command.dry_run);
    let mut paths = Vec::new();
    for (id, project) in owner.registered_projects() {
        let path = project::path(&spec.data_dir, id, &spec.profile);
        if command.dry_run {
            report.line(format_args!(
                "Project root: {:?}\nManaged overlay path: {path:?}",
                project.root
            ));
        }
        paths.push(path);
    }
    report.set("project_paths", paths);
    if command.dry_run {
        for generation in &owner.assets {
            let dir = spec.asset_dir(&generation.token);
            for path in generation.files.keys() {
                report.line(format_args!("Managed asset path: {:?}", dir.join(path)));
            }
        }
    }
    let (issues, incomplete, _) = if command.dry_run {
        preview
    } else {
        clean_outputs(&owner, false)?
    };
    if !command.dry_run && !incomplete {
        if owner.root_id.is_some()
            && root_identity(&owner.expected.root).is_ok_and(|root| root != owner.root_id)
        {
            owner.root_id = None;
        }
        owner.finish_clean();
        owner.write(&dir, false)?;
        report.set(
            "cleanup",
            if issues.is_empty() {
                "cleaned"
            } else {
                "partial"
            },
        );
    }
    if !issues.is_empty() {
        let reason = if !command.dry_run && !incomplete {
            Reason::CleanupPartial
        } else {
            Reason::CleanupFailed
        };
        report.problem(reason, &issues.join("\npryce: "));
        return Err(Failure::reported());
    }
    if !command.dry_run {
        report.line("Cleaned registered Profile outputs.");
    }
    Ok(())
}

fn current_exe() -> Checked<PathBuf> {
    env::current_exe()
        .map_err(|e| Reason::OperationFailed.io("cannot resolve the current Pryce executable", e))
}

fn resolve_bindings<T>(
    before: &Plan,
    owner: Option<&Owner>,
    resolve: impl FnOnce(&Plan) -> Checked<(Plan, T)>,
) -> Checked<(Plan, T)> {
    let Some(owner) = owner.filter(|owner| !owner.bindings.is_empty()) else {
        return resolve(before);
    };
    // Historical claims restrict new bindings without describing the native rows on disk.
    let mut history = before.clone();
    history.owners.extend(owner.bindings.clone());
    let (mut plan, details) = resolve(&history)?;
    plan.owners.retain(|id, binding| {
        owner.bindings.get(id) != Some(binding)
            || plan
                .accounts
                .values()
                .any(|account| account.provider == *id)
    });
    Ok((plan, details))
}

struct Desired {
    spec: Spec,
    before: Plan,
    published: bool,
    assets: Option<AssetGeneration>,
    project: Option<String>,
    project_issue: Option<Failure>,
    project_proxy: Option<String>,
    report: String,
}

impl Desired {
    fn resolve(
        mut spec: Spec,
        layers: config::Layers,
        owner: Option<&Owner>,
        path: Option<&Path>,
    ) -> Checked<Self> {
        let empty = Plan::default();
        let last = owner.map(Owner::native_plan).transpose()?.unwrap_or(&empty);
        let (plan, report) = resolve_bindings(last, owner, |history| {
            resolve::base(layers, &spec.config_dir, &spec.root, history)
        })?;
        let files = assets::read_sources(&spec.config_dir, &plan.assets).map_err(|failure| {
            if failure.reason == Reason::ConfigUnreadable {
                failure
            } else {
                failure.with_detail(|detail| format!("configuration error: {detail}"))
            }
        })?;
        let assets_changed = owner
            .and_then(|owner| owner.assets.last().map(|last| (owner, last)))
            .map_or(
                !plan.assets.is_empty() || !files.is_empty(),
                |(owner, last)| owner.expected.plan.assets != plan.assets || !last.matches(&files),
            );
        if let Some(owner) = owner {
            spec.generation.clone_from(&owner.expected.generation);
            spec.projects.clone_from(&owner.expected.projects);
        }
        if plan != *last || assets_changed {
            spec.generation = Some(fs::token());
        }
        let assets = assets_changed.then(|| AssetGeneration {
            token: spec.generation.clone().expect("new generation"),
            files: files
                .into_iter()
                .map(|(path, text)| (path, AssetFile { text, id: None }))
                .collect(),
        });
        spec.plan = plan;
        let mut desired = Self {
            spec,
            before: last.clone(),
            published: owner.is_some_and(|owner| owner.state == State::Published),
            assets,
            report,
            project: None,
            project_issue: None,
            project_proxy: None,
        };
        if let Some(path) = path {
            desired.resolve_project(path)?;
        }
        Ok(desired)
    }

    fn resolve_project(&mut self, path: &Path) -> Checked<()> {
        let spec = &mut self.spec;
        let root = project::canonical(path, false).map_err(|error| {
            Reason::ProjectInvalidPath.err(format!("project configuration error: {error}"))
        })?;
        let id = project::id(&root);
        let previous = spec.projects.get(&id);
        if previous.is_some_and(|project| project.root != root) {
            return Err(Reason::ProjectIdCollision
                .err("project ID collides with a different registered root"));
        }
        let (mut overlay, sources) =
            resolve::overlay_sources(&spec.config_dir, &spec.profile, &root, &id, &spec.plan)
                .map_err(|failure| {
                    failure.with_detail(|error| format!("project configuration error: {error}"))
                })?;
        overlay.generation.clone_from(&spec.generation);
        self.project_proxy.clone_from(&overlay.proxy);
        let output = spec.project_output(&id)?;
        let status = match output.check_overlay() {
            Ok(true) => "missing",
            Ok(false) if previous.is_some_and(|project| project.overlay == overlay) => "current",
            Ok(false) => "outdated",
            Err(failure) => {
                self.project_issue = Some(failure);
                "unknown"
            }
        };
        let matched = project::nearest(&spec.projects, &root).map_or_else(
            || "none".into(),
            |(_, project)| format!("{:?}", project.root),
        );
        self.report.push_str(&format!(
            "\nProject ID: {id}\nProject root: {root:?}\nMatched project root: {matched}\nProject overlay: {status}\n{sources}"
        ));
        if matches!(status, "missing" | "outdated") {
            spec.projects.insert(
                id.clone(),
                Registration {
                    root,
                    overlay,
                    receipt: None,
                },
            );
            self.project = Some(id);
        }
        Ok(())
    }

    fn check_native(&self) -> Checked<Option<pi::ModelChange>> {
        if self.published {
            recovery::check_binding(&self.before, &self.spec.plan)?;
        }
        pi::compare_models(
            &self.spec.root,
            &self.before,
            &self.spec.plan,
            !self.published,
        )
        .map_err(|failure| failure.with_detail(|error| self.spec.native_error(error)))
    }
}

struct Apply {
    desired: Desired,
    next: Option<recovery::Prepared>,
    installation: Option<(Proxies, Option<String>)>,
}

fn apply_preflight(
    spec: &Spec,
    layers: config::Layers,
    previous: Option<&Owner>,
    explicit: bool,
    command: &Command,
) -> Checked<Apply> {
    let pi = tools::check_pi(&spec.executable, explicit);
    let needs_install = command.install && !explicit && pi.is_err();
    if needs_install {
        spec.check_install_paths()?;
    }
    if let Some(owner) = previous.filter(|owner| owner.state == State::Publishing) {
        return Err(owner.interrupted_error());
    }
    let published = inspect(spec, previous)?;
    if let Some(path) = command.project.as_deref()
        && let Ok(root) = project::canonical(path, false)
    {
        let id = project::id(&root);
        let base = previous.filter(|_| published).map_or(spec, |o| &o.expected);
        if base.projects.get(&id).is_some_and(|p| p.root != root) {
            return Err(Reason::ProjectIdCollision
                .err("project ID collides with a different registered root"));
        }
        base.project_output(&id)?.check_overlay()?;
    }
    if let Some(owner) = previous {
        if published {
            recovery::check_registered_overlays(owner, None, None)?;
        }
        let live = owner.native_plan()?;
        pi::compare_models(&owner.expected.root, live, live, !published)
            .map_err(|failure| failure.with_detail(|error| owner.expected.native_error(error)))?;
    }
    let installation = if needs_install {
        spec.installation(&layers)
    } else {
        pi.map(|()| None)
    };
    let desired = Desired::resolve(spec.clone(), layers, previous, command.project.as_deref())?;
    if let Some(error) = &desired.project_issue {
        return Err(error.clone());
    }
    let native = desired.check_native()?;
    let installation = installation?;
    let current = published
        && previous.is_some_and(|owner| owner.expected == desired.spec)
        && native.is_none();
    let next = (!current)
        .then(|| recovery::Prepared::apply(&desired, previous, native))
        .transpose()?;
    Ok(Apply {
        desired,
        next,
        installation,
    })
}

pub fn manage(command: Command, report: &mut Report) -> Checked<()> {
    let config_dir = config::config_dir(&command)?;
    match command.action {
        Action::Init => {
            config::init(&config_dir, &command.name, command.starter, report)?;
            report.line(format_args!(
                "Initialized Profile configuration in {config_dir:?}."
            ));
            return Ok(());
        }
        Action::Clean => return clean(&config_dir, &command, report),
        _ if command.restore => return recovery::restore(&config_dir, &command, report),
        _ => {}
    }
    report.set("publication", "failed");
    let (spec, layers, explicit) = Spec::load(&config_dir, &command.name, current_exe()?)?;
    let dir = lock(&spec.data_dir, &spec.profile, false, false)?;
    let mut previous = owner(dir.as_ref(), &spec)?;
    let apply = apply_preflight(&spec, layers, previous.as_ref(), explicit, &command)?;
    let pending = previous.as_ref().is_some_and(recovery::pending_cleanup);
    if command.dry_run || (apply.next.is_none() && !command.install && !pending) {
        if apply.next.is_none() {
            report.set("publication", "current");
        }
        if command.dry_run {
            if let Some(owner) = &mut previous {
                recovery::await_cleanup(None, owner, report)?;
                if apply.desired.assets.is_some()
                    && let Some(expiring) = owner.assets.iter().rev().nth(1)
                {
                    recovery::prune_asset(owner, expiring, true)?;
                }
            }
            if command.install {
                if apply.installation.is_some() {
                    report.set("installation", "would_install");
                    report.line("Would install Pi in the default tool directory.");
                } else {
                    report.set("installation", "reused");
                    report.line("Would reuse the available Pi executable.");
                }
            }
        }
        report_resolution(report, &apply.desired.report);
        if apply.next.is_none() {
            report.line("Profile is already current.");
        } else {
            report.set("publication", "would_publish");
            report.line("Would publish Profile outputs.");
            spec.report_outputs(report, true);
            report.line(format_args!(
                "Pi executable: {:?}\nNative root: {:?}",
                spec.executable, spec.root
            ));
        }
        return Ok(());
    }
    drop(dir);
    let dir =
        lock(&spec.data_dir, &spec.profile, true, true)?.expect("created Profile lock directory");
    let (refreshed, layers, explicit) = Spec::load(&config_dir, &command.name, spec.pryce.clone())?;
    if refreshed.data_dir != spec.data_dir || !refreshed.same_paths(&spec) {
        return Err(Reason::PublicationOther
            .err("Profile paths changed during apply. Retry with the intended configuration."));
    }
    let mut previous = owner(Some(&dir), &refreshed)?;
    let Apply {
        desired,
        next,
        installation,
    } = apply_preflight(&refreshed, layers, previous.as_ref(), explicit, &command)?;
    if next.is_none() {
        report.set("publication", "current");
    }
    if let Some(owner) = &mut previous {
        recovery::await_cleanup(Some(&dir), owner, report)?;
    }
    if command.install {
        let installed = if let Some((proxies, choice)) = installation {
            report.set("installation", "failed");
            tools::install(
                &refreshed.tools_dir,
                &refreshed.executable,
                &proxies,
                choice.as_deref(),
            )?
        } else {
            false
        };
        report.set(
            "installation",
            if installed { "installed" } else { "reused" },
        );
        report.line(if installed {
            "Installed Pi in the default tool directory."
        } else {
            "Reused the available Pi executable."
        });
    }
    report_resolution(report, &desired.report);
    if let Some(next) = next {
        if let Some(owner) = &mut previous {
            recovery::reconcile_legacy(&dir, owner)?;
        }
        next.execute(&dir, previous.is_none(), report)?;
        let launcher = &desired.spec.launcher;
        if desired.published {
            report.line(format_args!("Updated Profile plan for {launcher:?}."));
        } else {
            report.line(format_args!("Published Profile launcher at {launcher:?}."));
        }
    } else {
        report.line("Profile is already current.");
    }
    Ok(())
}

fn report_resolution(report: &mut Report, resolution: &str) {
    if !resolution.trim().is_empty() {
        report.line(resolution.trim());
    }
}

fn invoked_entry(invoked: &Path) -> Result<PathBuf> {
    let selected = if invoked.as_os_str().as_encoded_bytes().contains(&b'/') {
        invoked.to_owned()
    } else {
        let path = env::var_os("PATH")
            .ok_or("PATH is missing. Invoke the Profile using its absolute launcher path.")?;
        env::split_paths(&path)
            .map(|dir| dir.join(invoked))
            .find(|candidate| candidate.is_file() && fs::executable(candidate))
            .ok_or("Profile launcher is missing from PATH. Invoke its absolute path or add its bin directory to PATH.")?
    };
    let directory = selected
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let directory = std::fs::canonicalize(directory)
        .map_err(|e| fs::error("cannot resolve the launcher directory", e))?;
    Ok(directory.join(selected.file_name().expect("validated launcher name")))
}

fn read_locator(dir: &Dir, name: &str) -> Result<Locator> {
    let locator: Locator = record(dir, &locator_name(name), "locator")?
        .ok_or_else(|| format!("Profile locator is missing. {RECOVER}"))?;
    if locator.version != VERSION {
        return Err(format!("unsupported locator version. {RECOVER}"));
    }
    if locator.profile != name || !fs::absolute(&locator.spec) {
        return Err(format!(
            "locator Profile or launch spec path does not match. {RECOVER}"
        ));
    }
    Ok(locator)
}

fn project_selection(spec: &Spec) -> Result<Option<&Overlay>> {
    if spec.projects.is_empty() {
        return Ok(None);
    }
    let cwd = std::fs::canonicalize(".")
        .map_err(|e| fs::error("cannot resolve the working directory", e))?;
    let Some((id, project)) = project::nearest(&spec.projects, &cwd) else {
        return Ok(None);
    };
    let remedy = || {
        format!(
            "Run: {} apply {} --project {}",
            spec.command_prefix(),
            spec.profile,
            shell_quote(&project.root)
        )
    };
    let output = spec
        .overlay_output(id)
        .map_err(|e| e.detail)?
        .expect("indexed overlay");
    match output.check() {
        Ok(Found::Matching) if project.overlay.generation != spec.generation => Err(format!(
            "project overlay is stale for {:?}. {}",
            project.root,
            remedy()
        )),
        Ok(Found::Matching) => Ok(Some(&project.overlay)),
        Ok(Found::Absent) => Err(format!(
            "project overlay is missing for {:?}. {}",
            project.root,
            remedy()
        )),
        Ok(Found::Replaced) => Err(output.overlay_conflict(None)),
        Err(error) => Err(output.overlay_conflict(Some(error))),
    }
}

pub fn launch(invoked: &Path, args: Vec<OsString>) -> Result<()> {
    let name = invoked.file_name().and_then(|name| name.to_str()).filter(|name| valid_name(name))
        .ok_or("invalid Profile launcher name. Invoke the launcher created by 'pryce apply <profile>'.")?;
    let path = invoked_entry(invoked)?;
    let bin = open_dir(parent(&path), false, "cannot inspect launcher directory")?
        .ok_or_else(|| format!("launcher directory is missing. {RECOVER}"))?;
    let locator = read_locator(&bin, name)?;
    let data = locator
        .spec
        .ancestors()
        .nth(4)
        .filter(|data| spec_path(data, name) == locator.spec)
        .ok_or_else(|| {
            format!("locator points outside the Profile's launch spec path. {RECOVER}")
        })?;
    let lock = lock(data, name, false, false)
        .map_err(|e| e.detail)?
        .ok_or_else(|| format!("Profile ownership directory is missing. {RECOVER_OWNER}"))?;
    if read_locator(&bin, name)? != locator {
        return Err(format!("locator changed during launch. {RECOVER}"));
    }
    let owner = Owner::read(&lock, data, name, None)
        .map_err(|e| e.detail)?
        .ok_or_else(|| format!("Profile ownership record is missing. {RECOVER_OWNER}"))?;
    if owner.state != State::Published {
        return Err(owner.incomplete());
    }
    let spec = &owner.expected;
    if path != spec.launcher || spec.pryce != current_exe().map_err(|e| e.detail)? {
        return Err(format!(
            "launcher, launch spec and ownership record do not match. {RECOVER}"
        ));
    }
    inspect(spec, Some(&owner)).map_err(|e| e.detail)?;
    let explicit = spec.executable != spec.tools_dir.join("pi/current/bin/pi");
    tools::check_pi(&spec.executable, explicit).map_err(|error| {
        format!(
            "{} If changing the published path, clean the Profile before applying again.",
            error.detail
        )
    })?;
    let mut host = process::Command::new(&spec.executable);
    let overlay = project_selection(spec)?;
    pi::prepare(
        &mut host,
        &args,
        &spec.config_dir,
        &spec.root,
        &spec.plan,
        overlay.and_then(|overlay| overlay.selection.as_deref()),
    )
    .map_err(|error| spec.native_error(error))?;
    let asset_dir = spec.asset_dir(
        owner
            .assets
            .last()
            .map_or("", |generation| &generation.token),
    );
    pi::asset_args(
        &mut host,
        &asset_dir,
        &spec.plan.assets,
        overlay.map(|overlay| &overlay.assets),
    )?;
    let one_shot = match env::var("PRYCE_PROXY") {
        Ok(choice) => Some(choice),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) => {
            return Err("invalid PRYCE_PROXY. Select a defined proxy, off or inherit.".into());
        }
    };
    let choice = one_shot
        .as_deref()
        .or(overlay.and_then(|overlay| overlay.proxy.as_deref()))
        .or(spec.plan.proxy.as_deref());
    proxy::configure(&mut host, &spec.plan.proxies, choice, false)?;
    // The lock's close-on-exec descriptor protects validation through process handoff.
    let error = host
        .args(args)
        .env("PI_CODING_AGENT_DIR", &spec.root)
        .env("PRYCE_PROFILE", name)
        .exec();
    Err(fs::error(
        &format!(
            "cannot execute Pi at {:?}. Check the executable and its interpreter",
            spec.executable
        ),
        error,
    ))
}
