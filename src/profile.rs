mod diagnostics;
mod recovery;

pub use diagnostics::diagnose;

use crate::{
    Result, assets,
    config::{self, Action, Command},
    ensure,
    fs::{self, Contents, Dir, Identity},
    pi,
    project::{self, Overlay, Registration},
    proxy::{self, Proxies},
    report::{Checked, Failure, IoReason, MapReason, OrFail, Reason, Report},
    resolve::{self, Plan},
    tools, valid_name,
};
use Reason::*;
use recovery::{SnapshotRef, Transaction};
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
const OVERLAY: &str = "project overlay";
const ROOT_CONFLICT: &str = "native root conflicts with Profile ownership";
const PROJ_COLLISION: &str = "project ID collides with a different registered root";
const RECOVER: &str = "Run 'pryce clean <profile>' and then 'pryce apply <profile>' with the owning config directory.";
const RECOVER_OWNER: &str = "Restore the matching ownership record or apply with a different Profile name or data directory.";

fn empty_plan(plan: &Plan) -> bool {
    *plan == Plan::default()
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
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

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    #[default]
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
                    Output::file(
                        ASSET,
                        dir.join(path),
                        file.text.as_bytes().to_vec(),
                        file.id,
                    ),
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
                    Err(e) => Some(format!(
                        "cannot clean compiled asset at {:?}: {e}",
                        output.path
                    )),
                },
            )
            .collect();
        (issues, matched)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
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

fn open_dir(path: &Path, create: bool, reason: Reason, label: &str) -> Checked<Option<Dir>> {
    Dir::open(path, create).io_err(reason, label)
}

fn create_dir(path: &Path, reason: Reason, label: &str) -> Checked<Dir> {
    Ok(open_dir(path, true, reason, label)?.expect("created directory"))
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("managed path has a parent")
}

fn entry(dir: &Dir, path: &Path) -> PathBuf {
    dir.entry(path.file_name().expect("managed path has a file name"))
}

fn record<T: DeserializeOwned>(dir: &Dir, name: &str, label: &str) -> Result<Option<T>> {
    fs::read(&dir.entry(name))
        .map_err(|e| fs::error(label, e))?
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
    fn load(config: &Path, profile: &str, pryce: PathBuf) -> Checked<(Self, config::Layers, bool)> {
        let layers = config::layers(config, profile)?;
        let (spec, explicit) =
            Self::from_paths(config, profile, pryce, config::paths(config, &layers.1)?)?;
        Ok((spec, layers, explicit))
    }

    fn from_paths(
        config: &Path,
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
            config_dir: config.to_owned(),
            data_dir: paths.data,
            tools_dir: paths.tools,
            bin_dir: paths.bin,
            executable: paths.pi,
            pryce,
            ..Self::default()
        };
        spec.validate(&spec.data_dir, profile, true)?;
        Ok((spec, paths.explicit_pi))
    }

    fn spec_path(&self) -> PathBuf {
        spec_path(&self.data_dir, &self.profile)
    }

    fn locator_path(&self) -> PathBuf {
        self.bin_dir.join(locator_name(&self.profile))
    }

    fn project_path(&self, id: &str) -> PathBuf {
        project::path(&self.data_dir, id, &self.profile)
    }

    fn check_project_id(&self, id: &str, root: &Path) -> Checked<()> {
        ProjectIdCollision.check(
            !self
                .projects
                .get(id)
                .is_some_and(|project| project.root != root),
            PROJ_COLLISION,
        )
    }

    fn asset_dir(&self, token: &str) -> PathBuf {
        self.data_dir
            .join("compiled/assets")
            .join(&self.profile)
            .join(token)
    }

    fn check_asset_dir(&self, dir: &Path, from_config: bool) -> Checked<()> {
        let roots = [
            self.config_dir.join("assets"),
            self.config_dir.join("playbooks"),
            self.tools_dir.join("pi"),
            self.executable.clone(),
        ];
        if let Some(path) = roots
            .into_iter()
            .chain(std::fs::canonicalize(&self.executable).ok())
            .find(|path| dir.starts_with(path) || path.starts_with(dir))
        {
            return (if from_config { ConfigPath } else { Ownership }).fail(format!(
                "compiled asset path conflict at {dir:?}: overlaps {path:?}. Set separate data, tool and asset source paths."
            ));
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
            return Ownership.fail(format!("invalid compiled asset paths. {RECOVER_OWNER}"));
        }
        if !generation.files.is_empty() {
            self.check_asset_dir(&self.asset_dir(&generation.token), from_config)?;
        }
        Ok(())
    }

    fn command_prefix(&self) -> String {
        format!(
            "PRYCE_DATA_DIR={} {} --config-dir {}",
            shell_quote(&self.data_dir),
            shell_quote(&self.pryce),
            shell_quote(&self.config_dir)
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
        let path_reason = if from_config { ConfigPath } else { Ownership };
        let check = |reason: Reason, ok: bool, message: &str| {
            reason.check(ok, format!("{message}. {RECOVER}"))
        };
        check(
            Ownership,
            self.version == VERSION,
            "unsupported launch spec version",
        )?;
        let absolute_paths = [
            &self.config_dir,
            &self.data_dir,
            &self.tools_dir,
            &self.bin_dir,
            &self.executable,
            &self.pryce,
        ];
        let matched = self.profile == name
            && self.host == "pi"
            && self.data_dir == data
            && self.root == data.join("roots").join(name)
            && self.launcher == self.bin_dir.join(name)
            && self.pryce != self.launcher
            && absolute_paths.iter().all(|path| fs::absolute(path));
        check(
            path_reason,
            matched,
            "launch spec paths or Profile identity do not match",
        )?;
        if reserved_tree(data, &self.launcher).is_some() {
            return path_reason
                .fail("launcher path overlaps Pryce state. Set bin_dir to a separate directory.");
        }
        if self.config_dir.starts_with(data.join("roots")) {
            return path_reason.fail(
                "config directory overlaps native roots. Choose a separate config directory.",
            );
        }
        let valid_projects = self.generation.as_deref().is_none_or(fs::valid_token)
            && self.projects.iter().all(|(id, project)| {
                fs::absolute(&project.root) && *id == project::id(&project.root)
            });
        check(
            Ownership,
            valid_projects,
            "invalid compiled project index or base generation",
        )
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
            return InstallConflict.fail(format!(
                "Pi installation path conflict at {tool:?}: overlaps Pryce state at {tree:?}. Set tools_dir outside this directory."
            ));
        }
        let current = tool.join("current");
        let owner = owner_dir(&self.data_dir, &self.profile).join(OWNER);
        let locator = self.locator_path();
        let spec = self.spec_path();
        let conflict = [&self.config_dir, &self.data_dir, &self.bin_dir]
            .into_iter()
            .find(|dir| dir.starts_with(&current))
            .or_else(|| {
                [&spec, &self.launcher, &locator, &owner]
                    .into_iter()
                    .find(|path| tool.starts_with(path) || path.starts_with(&current))
            });
        if let Some(path) = conflict {
            return InstallConflict.fail(format!(
                "Pi installation path conflict at {tool:?} or {current:?}: overlaps {path:?}. Set tools_dir or bin_dir to keep the paths separate."
            ));
        }
        Ok(())
    }

    fn report_outputs(&self, report: &mut Report, human: bool) {
        let locator = self.locator_path();
        let spec = self.spec_path();
        report.set("launcher_path", &self.launcher);
        report.set("locator_path", &locator);
        report.set("spec_path", &spec);
        if human {
            report.line(format_args!(
                "Launcher: {:?}\nLocator: {locator:?}\nLaunch spec: {spec:?}",
                self.launcher
            ));
        }
    }

    fn launch_output(&self, id: Option<Identity>) -> Checked<Output> {
        Output::json("launch spec", self.spec_path(), self, id)
    }

    fn overlay_output(&self, id: &str) -> Checked<Option<Output>> {
        self.projects
            .get(id)
            .map(|project| {
                Output::json(
                    OVERLAY,
                    self.project_path(id),
                    &project.overlay,
                    project.receipt,
                )
            })
            .transpose()
    }

    fn project_output(&self, id: &str) -> Checked<Output> {
        Ok(self
            .overlay_output(id)?
            .unwrap_or_else(|| Output::file(OVERLAY, self.project_path(id), Vec::new(), None)))
    }

    fn overlay_state(
        &self,
        id: &str,
        overlay: &mut Overlay,
    ) -> Checked<(&'static str, Output, Option<Failure>)> {
        overlay.generation.clone_from(&self.generation);
        let output = self.project_output(id)?;
        let registered = self.projects.get(id);
        Ok(match output.check_overlay() {
            Ok(true) => ("missing", output, None),
            Ok(false) if registered.is_some_and(|entry| entry.overlay == *overlay) => {
                ("current", output, None)
            }
            Ok(false) => ("outdated", output, None),
            Err(failure) => ("unknown", output, Some(failure)),
        })
    }

    fn outputs(&self, ids: OutputIds) -> Checked<[Output; 3]> {
        Ok([
            self.launch_output(ids.spec)?,
            Output::link(
                "launcher",
                self.launcher.clone(),
                self.pryce.clone(),
                ids.launcher,
            ),
            Output::json("locator", self.locator_path(), &self.locator(), ids.locator)?,
        ])
    }
}

impl Owner {
    fn read(dir: &Dir, data: &Path, name: &str, config: Option<&Path>) -> Checked<Option<Self>> {
        let Some(owner) = record::<Self>(dir, OWNER, "ownership record")
            .map_err(|e| Ownership.err(format!("{e}. {RECOVER_OWNER}")))?
        else {
            return Ok(None);
        };
        owner.validate(data, name, config)?;
        Ok(Some(owner))
    }

    fn validate(&self, data: &Path, name: &str, config: Option<&Path>) -> Checked<()> {
        let check =
            |ok: bool, message: &str| Ownership.check(ok, format!("{message}. {RECOVER_OWNER}"));
        if !matches!(self.version, VERSION | recovery::OWNER_VERSION) {
            return Ownership.fail("unsupported ownership record version. Use the Pryce version that created the record.");
        }
        check(
            self.profile == name
                && self.host == "pi"
                && self.expected.config_dir == self.config_dir,
            "ownership record does not match the Profile",
        )?;
        if config.is_some_and(|path| path != self.config_dir) {
            return Ownership.fail("Profile is owned by another config directory. Choose a different Profile name or data directory.");
        }
        self.expected.validate(data, name, false)?;
        if let Some((prior, _)) = &self.prior_spec {
            prior.validate(data, name, false)?;
            check(
                self.state == State::Publishing
                    && prior.config_dir == self.config_dir
                    && prior.same_paths(&self.expected),
                "invalid previous launch spec in ownership record",
            )?;
        }
        Ownership.check(
            fs::valid_token(&self.publication),
            "invalid publication identifier in ownership record",
        )?;
        let bad_pi = (self.version == VERSION
            && self.native_stage.is_some()
            && self.native_before.is_none())
            || (self.state == State::Published
                && (self.native_before.is_some() || self.native_stage.is_some()));
        check(
            !bad_pi,
            "invalid pending Pi publication in ownership record",
        )?;
        let bad_assets = self.assets.len() > 3
            || (self.state == State::Published
                && !self.expected.plan.assets.is_empty()
                && self.assets.is_empty());
        check(!bad_assets, "invalid compiled asset registry")?;
        for (index, generation) in self.assets.iter().enumerate() {
            self.expected.validate_assets(generation, false)?;
            check(
                !self.assets[..index]
                    .iter()
                    .any(|old| old.token == generation.token),
                "duplicate compiled asset generation",
            )?;
        }
        self.validate_protocol()
    }

    fn registered_projects(&self) -> impl Iterator<Item = (&String, &Registration)> {
        let current = &self.expected.projects;
        current.iter().chain(
            self.prior_spec
                .iter()
                .flat_map(|(spec, _)| &spec.projects)
                .filter(|(id, _)| !current.contains_key(*id)),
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
                (before, &self.expected.plan),
            )
            .map_err(|failure| failure.with_detail(|e| self.expected.native_error(e))),
            (Some(before), None) => Ok(before),
            _ => Ok(&self.expected.plan),
        }
    }

    fn check_native(&self) -> Checked<()> {
        let live = self.native_plan()?;
        pi::diff(
            &self.expected.root,
            live,
            live,
            self.state != State::Published,
        )
        .map(|_| ())
        .map_err(|failure| failure.with_detail(|e| self.expected.native_error(e)))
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
        fs::write_atomic(dir, OWNER, &bytes, new).map_err(|e| {
            // A rename may have succeeded before the directory sync failed.
            if fs::read(&dir.entry(OWNER)).is_ok_and(|live| live.as_deref() == Some(&bytes)) {
                let _ = dir.sync();
            }
            OperationFailed.io("cannot record Profile ownership", e)
        })
    }
}

fn lock(data: &Path, name: &str, create: bool, exclusive: bool) -> Checked<Option<Dir>> {
    let dir = open_dir(
        &owner_dir(data, name),
        create,
        OperationFailed,
        "cannot open Profile lock directory",
    )?;
    if let Some(dir) = &dir {
        dir.lock(exclusive)
            .io_err(OperationFailed, "cannot lock Profile")?;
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
    Ok(Owner::read(&dir, data, name, Some(config))?.map(|owner| (dir, owner)))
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
    fn file(label: &'static str, path: PathBuf, bytes: Vec<u8>, id: Option<Identity>) -> Self {
        Self {
            label,
            path,
            expected: Expected::File(bytes),
            id,
        }
    }

    fn json(
        label: &'static str,
        path: PathBuf,
        value: &impl Serialize,
        id: Option<Identity>,
    ) -> Checked<Self> {
        Ok(Self::file(
            label,
            path,
            json(value).reason(OperationFailed)?,
            id,
        ))
    }

    fn link(label: &'static str, path: PathBuf, target: PathBuf, id: Option<Identity>) -> Self {
        Self {
            label,
            path,
            expected: Expected::Link(target),
            id,
        }
    }

    fn overlay_failure(&self, reason: Reason, error: Option<String>) -> Failure {
        let head = format!(
            "project overlay at {:?} conflicts with its ownership record. {}",
            self.path,
            reason.remedy()
        );
        reason.err(error.map_or_else(|| head.clone(), |e| format!("{e}. {head}")))
    }

    fn overlay_conflict(&self, error: Option<String>) -> String {
        self.overlay_failure(ProjectOverlayConflict, error).detail
    }

    fn contents(&self) -> Contents<'_> {
        match &self.expected {
            Expected::File(bytes) => Contents::File(bytes),
            Expected::Link(target) => Contents::Link(target),
        }
    }

    fn check(&self) -> Result<Found> {
        let Some(dir) =
            Dir::open(parent(&self.path), false).map_err(|e| fs::error(self.label, e))?
        else {
            return Ok(Found::Absent);
        };
        self.check_at(&entry(&dir, &self.path), false)
            .map_err(|e| fs::error(self.label, e))
    }

    fn check_overlay(&self) -> Checked<bool> {
        let reason = if self.id.is_some() {
            ProjectOverlayConflict
        } else {
            ProjectOverlayAbsent
        };
        match self.check() {
            Ok(Found::Matching) => Ok(false),
            Ok(Found::Absent) => Ok(true),
            Ok(Found::Replaced) => Err(self.overlay_failure(reason, None)),
            Err(e) => Err(self.overlay_failure(reason, Some(e))),
        }
    }

    fn check_at(&self, path: &Path, staged: bool) -> io::Result<Found> {
        let Some(metadata) = fs::optional(std::fs::symlink_metadata(path))? else {
            return Ok(Found::Absent);
        };
        // Legacy outputs reserve the unique staging name before a receipt can exist.
        let owned = self.id == Some(Identity::from(&metadata))
            || (staged && self.id.is_none() && self.label != ASSET);
        Ok(if owned && self.contents().matches(path, &metadata)? {
            Found::Matching
        } else {
            Found::Replaced
        })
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
        let mut removal = Removal::default();
        let Some(dir) =
            Dir::open(parent(&self.path), false).map_err(|e| fs::error(self.label, e))?
        else {
            return Ok(removal);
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
                    removal.matched = true;
                    if !dry_run {
                        dir.remove_file(&path).map_err(error)?;
                    }
                }
                Found::Replaced => {
                    removal.conflict.get_or_insert_with(|| target.clone());
                }
                Found::Absent => {}
            }
        }
        Ok(removal)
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

    fn publish(&self, path: &Path) -> io::Result<()> {
        let source = self.dir.entry(&self.name);
        if !self.unchanged(&source) {
            return Err(io::Error::other("staged output changed during publication"));
        }
        fs::publish_file(&source, &entry(&self.dir, path))?;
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
    let Some(dir) = open_dir(path, false, Ownership, "cannot inspect native root")? else {
        return Ok(None);
    };
    let metadata =
        std::fs::metadata(dir.entry(".")).io_err(Ownership, "cannot inspect native root")?;
    Ok(Some(Identity::from(&metadata)))
}

fn inspect(spec: &Spec, owner: Option<&Owner>) -> Checked<bool> {
    let root = root_identity(&spec.root)?;
    if root.is_some() && root != owner.and_then(|owner| owner.root_id) {
        return Ownership.fail("native root already exists outside this ownership record. Choose a separate Profile name or data directory.");
    }
    if let Some(owner) = owner {
        match owner.state {
            State::Publishing => return PublicationIncomplete.fail(owner.incomplete()),
            State::Published if !owner.expected.same_paths(spec) => {
                return PublicationMoved.fail(format!(
                    "published Profile configuration changed. {RECOVER}"
                ));
            }
            _ => {}
        }
    }
    let published = owner.is_some_and(|owner| owner.state == State::Published);
    if published && root.is_none() {
        return PublicationDamaged.fail(format!("published native root is missing. {RECOVER}"));
    }
    let (expected, ids) = owner
        .filter(|_| published)
        .map_or((spec, OutputIds::default()), |owner| {
            (&owner.expected, owner.outputs)
        });
    for output in expected.outputs(ids)? {
        match output.check().reason(OutputPathUnreadable)? {
            Found::Matching if published => {}
            Found::Absent if !published => {}
            Found::Absent => {
                return PublicationDamaged
                    .fail(format!("published {} is missing. {RECOVER}", output.label));
            }
            _ if published => {
                return PublicationDamaged.fail(format!(
                    "published {} does not match ownership. {RECOVER}",
                    output.label
                ));
            }
            _ => {
                return OccupiedOutput.fail(format!(
                    "{} conflicts with an existing file or symlink. Move the conflicting entry before applying.",
                    output.label
                ));
            }
        }
    }
    for (output, _) in owner
        .and_then(|owner| owner.assets.last())
        .into_iter()
        .flat_map(|generation| generation.outputs(expected))
    {
        if output.check() != Ok(Found::Matching) {
            return PublicationDamaged.fail(format!(
                "compiled asset at {:?} is missing, replaced or unreadable. {RECOVER}",
                output.path
            ));
        }
    }
    Ok(published)
}

fn stage<'a>(output: &'a Output, token: &str) -> Checked<Staged<'a>> {
    let dir = create_dir(parent(&output.path), OutputPathUnreadable, output.label)?;
    Staged::new(dir, output.stage_name(token), output.contents())
        .io_err(OperationFailed, output.label)
}

fn clean_outputs(owner: &Owner, dry_run: bool) -> Checked<(Vec<String>, bool, bool)> {
    let mut issues = Vec::new();
    let mut incomplete = false;
    let mut matched = false;
    let prefix = owner.expected.command_prefix();
    let mut remove = |output: Output, prior: Option<Output>| {
        let is_overlay = output.label == OVERLAY;
        let message = match output.remove(
            prior.as_ref(),
            &owner.publication,
            dry_run,
            owner.version == VERSION,
        ) {
            Err(e) => {
                incomplete = true;
                if is_overlay {
                    output.overlay_conflict(Some(e))
                } else {
                    e
                }
            }
            Ok(removal) => {
                matched |= removal.matched;
                if removal.conflict.is_none() {
                    return;
                }
                if is_overlay {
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
        issues.push(if is_overlay {
            format!("{message} Run: {prefix} clean {}", owner.profile)
        } else {
            message
        });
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
        issues.extend(conflicts.into_iter().map(|conflict| {
            format!(
                "{conflict}. Move the conflicting entry aside, then run {prefix} clean {}.",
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
        return owner.unregister(&dir, path, command.dry_run, report);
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
            report.problem(CleanupFailed, &preview.0.join("\npryce: "));
            return Err(Failure::reported());
        }
        Ownership.check(
            !root_identity(&owner.expected.root)?.is_some_and(|id| Some(id) != owner.root_id),
            ROOT_CONFLICT,
        )?;
    }
    owner.clean_intent(&dir, command.dry_run)?;
    let spec = &owner.expected;
    spec.report_outputs(report, command.dry_run);
    let paths: Vec<_> = owner
        .registered_projects()
        .map(|(id, project)| {
            let path = spec.project_path(id);
            if command.dry_run {
                report.line(format_args!(
                    "Project root: {:?}\nManaged overlay path: {path:?}",
                    project.root
                ));
            }
            path
        })
        .collect();
    report.set("project_paths", paths);
    if command.dry_run {
        report.heading(if preview.2 {
            "Would clean matching registered outputs."
        } else {
            "Would clean matching registered outputs.\nWould unregister projects and revoke recovery eligibility. Native state is preserved."
        });
        if owner.backup.is_some() {
            report.set("recovery", "would_revoke");
        }
        for generation in &owner.assets {
            let dir = spec.asset_dir(&generation.token);
            generation.files.keys().for_each(|path| {
                report.line(format_args!("Managed asset path: {:?}", dir.join(path)))
            });
        }
    } else {
        report.set("cleanup", "pending");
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
        report.problem(
            if !command.dry_run && !incomplete {
                CleanupPartial
            } else {
                CleanupFailed
            },
            &issues.join("\npryce: "),
        );
        return Err(Failure::reported());
    }
    if !command.dry_run {
        report.line("Cleaned registered Profile outputs.");
    }
    Ok(())
}

fn current_exe() -> Checked<PathBuf> {
    env::current_exe().io_err(
        OperationFailed,
        "cannot resolve the current Pryce executable",
    )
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
            if failure.reason == ConfigUnreadable {
                failure
            } else {
                failure.with_detail(|detail| format!("configuration error: {detail}"))
            }
        })?;
        let changed = owner
            .and_then(|owner| owner.assets.last().map(|last| (owner, last)))
            .map_or(
                !plan.assets.is_empty() || !files.is_empty(),
                |(owner, last)| owner.expected.plan.assets != plan.assets || !last.matches(&files),
            );
        if let Some(owner) = owner {
            spec.generation.clone_from(&owner.expected.generation);
            spec.projects.clone_from(&owner.expected.projects);
        }
        if plan != *last || changed {
            spec.generation = Some(fs::token());
        }
        let assets = changed.then(|| AssetGeneration {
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
        };
        if let Some(path) = path {
            desired.resolve_project(path)?;
        }
        Ok(desired)
    }

    fn resolve_project(&mut self, path: &Path) -> Checked<()> {
        let spec = &mut self.spec;
        let root = project::canonical(path, false)
            .map_err(|e| ProjectInvalidPath.err(format!("project configuration error: {e}")))?;
        let id = project::id(&root);
        spec.check_project_id(&id, &root)?;
        let (mut overlay, sources) =
            resolve::overlay_sources(&spec.config_dir, &spec.profile, &root, &id, &spec.plan)
                .map_err(|failure| {
                    failure.with_detail(|e| format!("project configuration error: {e}"))
                })?;
        let (status, _, issue) = spec.overlay_state(&id, &mut overlay)?;
        self.project_issue = issue;
        let matched = project::nearest(&spec.projects, &root).map_or_else(
            || "none".into(),
            |(_, project)| format!("{:?}", project.root),
        );
        self.report.push_str(&format!("\nProject ID: {id}\nProject root: {root:?}\nMatched project root: {matched}\nProject overlay: {status}\n{sources}"));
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
        pi::diff(
            &self.spec.root,
            &self.before,
            &self.spec.plan,
            !self.published,
        )
        .map_err(|failure| failure.with_detail(|e| self.spec.native_error(e)))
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
        let base = previous
            .filter(|_| published)
            .map_or(spec, |owner| &owner.expected);
        base.check_project_id(&id, &root)?;
        base.project_output(&id)?.check_overlay()?;
    }
    if let Some(owner) = previous {
        if published {
            owner.check_registered_overlays(None, None)?;
        }
        owner.check_native()?;
    }
    let installation = if needs_install {
        tools::preflight(&spec.tools_dir, &spec.executable)
            .and_then(|ready| ready.then(|| resolve::install_policy(&layers)).transpose())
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
    let config = config::config_dir(&command)?;
    match command.action {
        Action::Init => {
            config::init(&config, &command.name, command.starter, report)?;
            report.line(format_args!(
                "Initialized Profile configuration in {config:?}."
            ));
            return Ok(());
        }
        Action::Clean => return clean(&config, &command, report),
        _ if command.restore => return recovery::restore(&config, &command, report),
        _ => {}
    }
    report.set("publication", "failed");
    let (mut spec, layers, explicit) = Spec::load(&config, &command.name, current_exe()?)?;
    let mut dir = lock(&spec.data_dir, &spec.profile, false, false)?;
    let read_owner = |dir: Option<&Dir>, spec: &Spec| {
        dir.map(|dir| Owner::read(dir, &spec.data_dir, &spec.profile, Some(&spec.config_dir)))
            .transpose()
            .map(Option::flatten)
    };
    let mut previous = read_owner(dir.as_ref(), &spec)?;
    let mut apply = apply_preflight(&spec, layers, previous.as_ref(), explicit, &command)?;
    let need_write = !command.dry_run
        && (apply.next.is_some()
            || command.install
            || previous.as_ref().is_some_and(Owner::pending_cleanup));
    if need_write {
        drop(dir);
        let exclusive = lock(&spec.data_dir, &spec.profile, true, true)?
            .expect("created Profile lock directory");
        let (refreshed, layers, explicit) = Spec::load(&config, &command.name, spec.pryce.clone())?;
        if refreshed.data_dir != spec.data_dir || !refreshed.same_paths(&spec) {
            return PublicationOther.fail(
                "Profile paths changed during apply. Retry with the intended configuration.",
            );
        }
        spec = refreshed;
        previous = read_owner(Some(&exclusive), &spec)?;
        apply = apply_preflight(&spec, layers, previous.as_ref(), explicit, &command)?;
        dir = Some(exclusive);
    }
    if apply.next.is_none() {
        report.set("publication", "current");
    }
    let write_dir = need_write.then(|| dir.as_ref().expect("exclusive lock"));
    if (command.dry_run || need_write)
        && let Some(owner) = &mut previous
    {
        owner.await_cleanup(write_dir, report)?;
        if command.dry_run
            && apply.desired.assets.is_some()
            && let Some(expired) = owner.assets.iter().rev().nth(1)
        {
            owner.prune_asset(expired, true)?;
        }
    }
    if command.install {
        let (status, message) = if command.dry_run {
            if apply.installation.is_some() {
                (
                    "would_install",
                    "Would install Pi in the default tool directory.",
                )
            } else {
                ("reused", "Would reuse the available Pi executable.")
            }
        } else {
            let installed = match apply.installation {
                Some((proxies, choice)) => {
                    report.set("installation", "failed");
                    tools::install(
                        &spec.tools_dir,
                        &spec.executable,
                        &proxies,
                        choice.as_deref(),
                    )?
                }
                None => false,
            };
            if installed {
                ("installed", "Installed Pi in the default tool directory.")
            } else {
                ("reused", "Reused the available Pi executable.")
            }
        };
        report.set("installation", status);
        report.line(message);
    }
    if !apply.desired.report.trim().is_empty() {
        report.line(apply.desired.report.trim());
    }
    match (apply.next, write_dir) {
        (None, _) => report.line("Profile is already current."),
        (Some(_), None) => {
            report.set("publication", "would_publish");
            report.line("Would publish Profile outputs.");
            spec.report_outputs(report, true);
            report.line(format_args!(
                "Pi executable: {:?}\nNative root: {:?}",
                spec.executable, spec.root
            ));
        }
        (Some(next), Some(dir)) => {
            if let Some(owner) = &mut previous {
                owner.reconcile_legacy(dir)?;
            }
            next.execute(dir, previous.is_none(), report)?;
            let verb = if apply.desired.published {
                "Updated Profile plan for"
            } else {
                "Published Profile launcher at"
            };
            report.line(format_args!("{verb} {:?}.", apply.desired.spec.launcher));
        }
    }
    Ok(())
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
    let dir = selected
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = std::fs::canonicalize(dir)
        .map_err(|e| fs::error("cannot resolve the launcher directory", e))?;
    Ok(dir.join(selected.file_name().expect("validated launcher name")))
}

fn read_locator(dir: &Dir, name: &str) -> Result<Locator> {
    let locator: Locator = record(dir, &locator_name(name), "locator")?
        .ok_or_else(|| format!("Profile locator is missing. {RECOVER}"))?;
    ensure(
        locator.version == VERSION,
        format!("unsupported locator version. {RECOVER}"),
    )?;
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
        Err(e) => Err(output.overlay_conflict(Some(e))),
    }
}

pub fn launch(invoked: &Path, args: Vec<OsString>) -> Result<()> {
    let recover = |message: &str| format!("{message}. {RECOVER}");
    let recover_owner = |message: &str| format!("{message}. {RECOVER_OWNER}");
    let name = invoked.file_name().and_then(|name| name.to_str()).filter(|name| valid_name(name))
        .ok_or("invalid Profile launcher name. Invoke the launcher created by 'pryce apply <profile>'.")?;
    let path = invoked_entry(invoked)?;
    let bin = Dir::open(parent(&path), false)
        .map_err(|e| fs::error("cannot inspect launcher directory", e))?
        .ok_or_else(|| recover("launcher directory is missing"))?;
    let locator = read_locator(&bin, name)?;
    let data = locator
        .spec
        .ancestors()
        .nth(4)
        .filter(|dir| spec_path(dir, name) == locator.spec)
        .ok_or_else(|| recover("locator points outside the Profile's launch spec path"))?;
    let lock = lock(data, name, false, false)
        .map_err(|e| e.detail)?
        .ok_or_else(|| recover_owner("Profile ownership directory is missing"))?;
    ensure(
        read_locator(&bin, name)? == locator,
        recover("locator changed during launch"),
    )?;
    let owner = Owner::read(&lock, data, name, None)
        .map_err(|e| e.detail)?
        .ok_or_else(|| recover_owner("Profile ownership record is missing"))?;
    ensure(owner.state == State::Published, owner.incomplete())?;
    let spec = &owner.expected;
    ensure(
        path == spec.launcher && spec.pryce == current_exe().map_err(|e| e.detail)?,
        recover("launcher, launch spec and ownership record do not match"),
    )?;
    inspect(spec, Some(&owner)).map_err(|e| e.detail)?;
    let explicit = spec.executable != spec.tools_dir.join("pi/current/bin/pi");
    tools::check_pi(&spec.executable, explicit).map_err(|e| {
        format!(
            "{} If changing the published path, clean the Profile before applying again.",
            e.detail
        )
    })?;
    let mut host = process::Command::new(&spec.executable);
    let overlay = project_selection(spec)?;
    pi::prepare(
        &mut host,
        &args,
        (&spec.config_dir, &spec.root),
        &spec.plan,
        overlay.and_then(|overlay| overlay.selection.as_deref()),
    )
    .map_err(|e| spec.native_error(e))?;
    let asset_dir = spec.asset_dir(owner.assets.last().map_or("", |asset| &asset.token));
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
