use crate::{
    Result,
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
    env,
    ffi::OsString,
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process,
};

const VERSION: u32 = 1;
const OWNER: &str = "owner.json";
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

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    version: u32,
    config_dir: PathBuf,
    profile: String,
    host: String,
    state: State,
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
    ) -> Result<(Self, config::Layers, bool)> {
        let layers = config::layers(config_dir, profile)?;
        let paths = config::paths(config_dir, &layers.1)?;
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
        spec.validate(&spec.data_dir, profile)?;
        Ok((spec, layers, paths.explicit_pi))
    }

    fn spec_path(&self) -> PathBuf {
        spec_path(&self.data_dir, &self.profile)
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

    fn validate(&self, data: &Path, name: &str) -> Result<()> {
        if self.version != VERSION {
            return Err(format!("unsupported launch spec version. {RECOVER}"));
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
            return Err(format!(
                "launch spec paths or Profile identity do not match. {RECOVER}"
            ));
        }
        if reserved_tree(data, &self.launcher).is_some() {
            return Err(
                "launcher path overlaps Pryce state. Set bin_dir to a separate directory.".into(),
            );
        }
        if self.config_dir.starts_with(data.join("roots")) {
            return Err(
                "config directory overlaps native roots. Choose a separate config directory."
                    .into(),
            );
        }
        if self
            .generation
            .as_deref()
            .is_some_and(|value| !fs::valid_token(value))
            || self.projects.iter().any(|(id, project)| {
                !fs::absolute(&project.root) || *id != project::id(&project.root)
            })
        {
            return Err(format!(
                "invalid compiled project index or base generation. {RECOVER}"
            ));
        }
        Ok(())
    }

    fn same_paths(&self, other: &Self) -> bool {
        self.bin_dir == other.bin_dir
            && self.tools_dir == other.tools_dir
            && self.executable == other.executable
            && self.pryce == other.pryce
    }

    fn check_install_paths(&self) -> Result<()> {
        let tool = self.tools_dir.join("pi");
        if let Some(tree) = reserved_tree(&self.data_dir, &tool) {
            return Err(format!(
                "Pi installation path conflict at {tool:?}: overlaps Pryce state at {tree:?}. Set tools_dir outside this directory."
            ));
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
            return Err(format!(
                "Pi installation path conflict at {tool:?} or {current:?}: overlaps {path:?}. Set tools_dir or bin_dir to keep the paths separate."
            ));
        }
        Ok(())
    }

    fn installation(&self, layers: &config::Layers) -> Result<Option<(Proxies, Option<String>)>> {
        if !tools::preflight(&self.tools_dir, &self.executable)? {
            return Ok(None);
        }
        resolve::install_policy(layers).map(Some)
    }

    fn launch_output(&self, id: Option<Identity>) -> Result<Output> {
        Ok(Output {
            label: "launch spec",
            path: self.spec_path(),
            expected: Expected::File(json(self)?),
            id,
        })
    }

    fn overlay_output(&self, id: &str) -> Result<Option<Output>> {
        self.projects
            .get(id)
            .map(|project| {
                Ok(Output {
                    label: "project overlay",
                    path: project::path(&self.data_dir, id, &self.profile),
                    expected: Expected::File(json(&project.overlay)?),
                    id: project.receipt,
                })
            })
            .transpose()
    }

    fn outputs(&self, ids: OutputIds) -> Result<[Output; 3]> {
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
                expected: Expected::File(json(&self.locator())?),
                id: ids.locator,
            },
        ])
    }
}

impl Owner {
    fn read(dir: &Dir, data: &Path, name: &str, config: Option<&Path>) -> Result<Option<Self>> {
        let owner: Option<Self> = record(dir, OWNER, "ownership record")
            .map_err(|error| format!("{error}. {RECOVER_OWNER}"))?;
        let Some(owner) = owner else { return Ok(None) };
        if owner.version != VERSION {
            return Err("unsupported ownership record version. Use the Pryce version that created the record.".into());
        }
        if owner.profile != name
            || owner.host != "pi"
            || owner.expected.config_dir != owner.config_dir
        {
            return Err(format!(
                "ownership record does not match the Profile. {RECOVER_OWNER}"
            ));
        }
        if config.is_some_and(|config| config != owner.config_dir) {
            return Err("Profile is owned by another config directory. Choose a different Profile name or data directory.".into());
        }
        owner.expected.validate(data, name)?;
        if let Some((prior, _)) = &owner.prior_spec {
            prior.validate(data, name)?;
            if owner.state != State::Publishing
                || prior.config_dir != owner.config_dir
                || !prior.same_paths(&owner.expected)
            {
                return Err(format!(
                    "invalid previous launch spec in ownership record. {RECOVER_OWNER}"
                ));
            }
        }
        if !fs::valid_token(&owner.publication) {
            return Err("invalid publication identifier in ownership record".into());
        }
        if (owner.native_stage.is_some() && owner.native_before.is_none())
            || (owner.state == State::Published && owner.native_before.is_some())
        {
            return Err(format!(
                "invalid pending Pi publication in ownership record. {RECOVER_OWNER}"
            ));
        }
        Ok(Some(owner))
    }

    fn native_plan(&self) -> Result<&Plan> {
        match (&self.native_before, self.native_stage) {
            (Some(before), Some(id)) => pi::pending_plan(
                &self.expected.root,
                &self.publication,
                id,
                before,
                &self.expected.plan,
            )
            .map_err(|error| self.expected.native_error(error)),
            (Some(before), None) => Ok(before),
            _ => Ok(&self.expected.plan),
        }
    }

    fn finish_clean(&mut self) {
        self.state = State::Idle;
        self.prior_spec = None;
        self.expected.projects.clear();
        if self.native_stage.is_none()
            && let Some(before) = self.native_before.take()
        {
            self.expected.plan = before;
        }
    }

    fn write(&self, dir: &Dir, new: bool) -> Result<()> {
        fs::write_atomic(dir, OWNER, &json(self)?, new)
            .map_err(|e| fs::error("cannot record Profile ownership", e))
    }
}

fn lock(data: &Path, name: &str, create: bool, exclusive: bool) -> Result<Option<Dir>> {
    let dir = open_dir(
        &owner_dir(data, name),
        create,
        "cannot open Profile lock directory",
    )?;
    if let Some(dir) = &dir {
        dir.lock(exclusive)
            .map_err(|e| fs::error("cannot lock Profile", e))?;
    }
    Ok(dir)
}

fn owner(dir: Option<&Dir>, spec: &Spec) -> Result<Option<Owner>> {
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

impl Output {
    fn overlay_conflict(&self) -> String {
        format!(
            "project overlay at {:?} conflicts with its ownership record. Move the conflicting entry aside to preserve it, then retry.",
            self.path
        )
    }

    fn overlay_error(&self, error: String) -> String {
        format!("{error}. {}", self.overlay_conflict())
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

    fn check_at(&self, path: &Path, staged: bool) -> io::Result<Found> {
        let Some(metadata) = fs::optional(std::fs::symlink_metadata(path))? else {
            return Ok(Found::Absent);
        };
        // The owner reserves this unique staging name before a receipt can exist.
        let owned = self.id == Some(Identity::from(&metadata)) || (staged && self.id.is_none());
        if owned && self.contents().matches(path, &metadata)? {
            Ok(Found::Matching)
        } else {
            Ok(Found::Replaced)
        }
    }

    fn stage_name(&self, token: &str) -> String {
        format!(".pryce-{token}-{}", self.label.replace(' ', "-"))
    }

    fn remove(&self, prior: Option<&Self>, token: &str, dry_run: bool) -> Result<bool> {
        let Some(dir) = open_dir(parent(&self.path), false, self.label)? else {
            return Ok(true);
        };
        let remove = || {
            let mut safe = true;
            for (path, staged) in [
                (entry(&dir, &self.path), false),
                (dir.entry(self.stage_name(token)), true),
            ] {
                let mut found = self.check_at(&path, staged)?;
                if found == Found::Replaced
                    && !staged
                    && let Some(prior) = prior
                {
                    found = prior.check_at(&path, false)?;
                }
                match found {
                    Found::Matching if !dry_run => {
                        std::fs::remove_file(path)?;
                        dir.sync()?;
                    }
                    Found::Replaced => safe = false,
                    _ => {}
                }
            }
            Ok(safe)
        };
        remove().map_err(|e| fs::error(self.label, e))
    }
}

struct Staged {
    dir: Dir,
    name: String,
    id: Identity,
    native: bool,
    remove_on_drop: bool,
}

impl Staged {
    fn new(dir: Dir, name: String, contents: Contents<'_>, native: bool) -> io::Result<Self> {
        let id = contents.create(&dir.entry(&name))?;
        let staged = Self {
            dir,
            name,
            id,
            native,
            remove_on_drop: true,
        };
        staged.dir.sync()?;
        Ok(staged)
    }

    fn rename(&self, path: &Path) -> io::Result<()> {
        fs::publish_file(&self.dir.entry(&self.name), &entry(&self.dir, path))
    }

    fn publish(&self, path: &Path) -> io::Result<()> {
        self.rename(path)?;
        self.dir.sync()
    }

    fn replace(&self, output: &Output, require_existing: bool) -> Result<()> {
        let target = entry(&self.dir, &output.path);
        let result = match output.check_at(&target, false) {
            Ok(Found::Matching) => {
                std::fs::rename(self.dir.entry(&self.name), target).and_then(|()| self.dir.sync())
            }
            Ok(Found::Absent) if !require_existing => self.publish(&output.path),
            Ok(_) => {
                return Err(format!(
                    "{} changed during publication. {RECOVER}",
                    output.label
                ));
            }
            Err(e) => Err(e),
        };
        result.map_err(|e| fs::error(output.label, e))
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let path = self.dir.entry(&self.name);
        if self.remove_on_drop
            && std::fs::symlink_metadata(&path)
                .is_ok_and(|metadata| Identity::from(&metadata) == self.id)
        {
            let _ = if self.native {
                std::fs::remove_dir(path)
            } else {
                std::fs::remove_file(path)
            };
        }
    }
}

fn root_identity(path: &Path) -> Result<Option<Identity>> {
    let Some(dir) = open_dir(path, false, "cannot inspect native root")? else {
        return Ok(None);
    };
    let metadata = std::fs::metadata(dir.entry("."))
        .map_err(|e| fs::error("cannot inspect native root", e))?;
    Ok(Some(Identity::from(&metadata)))
}

fn inspect(spec: &Spec, owner: Option<&Owner>) -> Result<bool> {
    let root = root_identity(&spec.root)?;
    if root.is_some() && root != owner.and_then(|owner| owner.root_id) {
        return Err("native root already exists outside this ownership record. Choose a separate Profile name or data directory.".into());
    }
    if let Some(owner) = owner {
        match owner.state {
            State::Publishing => {
                return Err(format!("Profile publication is incomplete. {RECOVER}"));
            }
            State::Published if !owner.expected.same_paths(spec) => {
                return Err(format!(
                    "published Profile configuration changed. {RECOVER}"
                ));
            }
            _ => {}
        }
    }
    let published = owner.is_some_and(|owner| owner.state == State::Published);
    if published && root.is_none() {
        return Err(format!("published native root is missing. {RECOVER}"));
    }
    let (expected, ids) = owner
        .filter(|_| published)
        .map_or((spec, OutputIds::default()), |owner| {
            (&owner.expected, owner.outputs)
        });
    for output in expected.outputs(ids)? {
        match output.check()? {
            Found::Matching if published => {}
            Found::Absent if !published => {}
            Found::Absent => {
                return Err(format!("published {} is missing. {RECOVER}", output.label));
            }
            _ if published => {
                return Err(format!(
                    "published {} does not match ownership. {RECOVER}",
                    output.label
                ));
            }
            _ => {
                return Err(format!(
                    "{} conflicts with an existing file or symlink. Move the conflicting entry before applying.",
                    output.label
                ));
            }
        }
    }
    Ok(published)
}

fn stage(output: &Output, token: &str) -> Result<Staged> {
    let dir =
        open_dir(parent(&output.path), true, output.label)?.expect("created output directory");
    Staged::new(dir, output.stage_name(token), output.contents(), false)
        .map_err(|e| fs::error(output.label, e))
}

fn stage_overlay(dir: &Dir, owner: &mut Owner, id: Option<&str>) -> Result<Option<Staged>> {
    let Some(id) = id else { return Ok(None) };
    let Some(output) = owner.expected.overlay_output(id)? else {
        return Ok(None);
    };
    let staged = stage(&output, &owner.publication)?;
    owner
        .expected
        .projects
        .get_mut(id)
        .expect("registered project")
        .receipt = Some(staged.id);
    // The launch spec bytes include this receipt, so record it before staging that file.
    owner.write(dir, false)?;
    Ok(Some(staged))
}

fn apply_native(dir: &Dir, owner: &mut Owner, before: &Plan, repair: bool) -> Result<()> {
    let change = pi::model_change(&owner.expected.root, before, &owner.expected.plan, repair)
        .map_err(|error| owner.expected.native_error(error))?;
    if let Some(change) = change {
        let token = owner.publication.clone();
        change.publish(&token, |id| {
            owner.native_before.get_or_insert_with(|| before.clone());
            owner.native_stage = Some(id);
            owner.write(dir, false)
        })?;
    }
    if owner.native_before.is_some() {
        owner.native_before = None;
        owner.native_stage = None;
        owner.write(dir, false)?;
    }
    Ok(())
}

fn publish(
    dir: &Dir,
    spec: Spec,
    previous: Option<Owner>,
    before: &Plan,
    project: Option<&str>,
) -> Result<()> {
    let mut owned_root = root_identity(&spec.root)?;
    if owned_root.is_some() && owned_root != previous.as_ref().and_then(|owner| owner.root_id) {
        return Err(
            "native root changed during apply. Choose a separate Profile name or data directory."
                .into(),
        );
    }
    let mut owner = Owner {
        version: VERSION,
        config_dir: spec.config_dir.clone(),
        profile: spec.profile.clone(),
        host: spec.host.clone(),
        state: State::Publishing,
        native_before: (spec.plan != *before).then(|| before.clone()),
        native_stage: None,
        expected: spec,
        root_id: owned_root,
        outputs: OutputIds::default(),
        publication: fs::token(),
        prior_spec: None,
    };
    owner.write(dir, previous.is_none())?;

    // Keep the staged inode allocated until its pending identity is cleared on disk.
    let mut pending_root = None;
    let result = (|| {
        if let Some(previous) = &previous
            && let Some(id) = previous.native_stage
        {
            pi::discard_stage(
                &previous.expected.root,
                &previous.publication,
                id,
                before,
                &previous.expected.plan,
            )?;
        }
        if owned_root.is_none() {
            let parent = open_dir(
                parent(&owner.expected.root),
                true,
                "cannot create native roots directory",
            )?
            .expect("created native roots directory");
            let pending = Staged::new(
                parent,
                format!(".pryce-{}-root", owner.publication),
                Contents::Directory,
                true,
            )
            .map_err(|e| fs::error("cannot stage native root", e))?;
            owner.root_id = Some(pending.id);
            pending_root = Some(pending);
        }
        let overlay = stage_overlay(dir, &mut owner, project)?;
        let outputs = owner.expected.outputs(OutputIds::default())?;
        let staged = [
            stage(&outputs[0], &owner.publication)?,
            stage(&outputs[1], &owner.publication)?,
            stage(&outputs[2], &owner.publication)?,
        ];
        owner.outputs = OutputIds {
            spec: Some(staged[0].id),
            launcher: Some(staged[1].id),
            locator: Some(staged[2].id),
        };
        owner.write(dir, false)?;

        if let Some(root) = &pending_root {
            root.rename(&owner.expected.root)
                .map_err(|e| fs::error("cannot publish native root", e))?;
            owned_root = Some(root.id);
            root.dir
                .sync()
                .map_err(|e| fs::error("cannot sync native roots directory", e))?;
        }
        apply_native(dir, &mut owner, before, true)?;
        if let (Some(staged), Some(id)) = (overlay, project) {
            let path = project::path(&owner.expected.data_dir, id, &owner.profile);
            staged
                .publish(&path)
                .map_err(|e| fs::error("project overlay", e))?;
        }
        for (staged, output) in staged.iter().zip(&outputs) {
            staged
                .publish(&output.path)
                .map_err(|e| fs::error(output.label, e))?;
        }
        owner.state = State::Published;
        owner.write(dir, false)
    })();
    if let Err(error) = result {
        owner.root_id = owned_root;
        owner.state = State::Publishing;
        let mut recovered = owner.write(dir, false).is_ok();
        if !recovered && let Some(root) = &mut pending_root {
            root.remove_on_drop = false;
        }
        // No output can reach its live path before all staging receipts are assigned.
        if recovered
            && (owner.outputs.spec.is_none()
                || clean_outputs(&owner, false).is_ok_and(|(_, incomplete)| !incomplete))
        {
            owner.finish_clean();
            recovered = owner.write(dir, false).is_ok();
        } else {
            recovered = false;
        }
        return if recovered {
            Err(error)
        } else {
            Err(format!("{error}. {RECOVER}"))
        };
    }
    Ok(())
}

fn update(
    dir: &Dir,
    spec: Spec,
    mut owner: Owner,
    before: &Plan,
    project: Option<&str>,
) -> Result<()> {
    owner.state = State::Publishing;
    let prior = std::mem::replace(&mut owner.expected, spec);
    owner.prior_spec = Some((prior, owner.outputs.spec.take()));
    owner.native_before = (owner.expected.plan != *before).then(|| before.clone());
    owner.publication = fs::token();
    owner.write(dir, false)?;

    let result = (|| {
        let overlay = stage_overlay(dir, &mut owner, project)?;
        let staged = stage(&owner.expected.launch_output(None)?, &owner.publication)?;
        owner.outputs.spec = Some(staged.id);
        owner.write(dir, false)?;
        if owner.native_before.is_some() {
            apply_native(dir, &mut owner, before, false)?;
        }
        let (prior, prior_id) = owner.prior_spec.as_ref().expect("recorded previous spec");
        let old_spec = prior.launch_output(*prior_id)?;
        if let Some(id) = project {
            let old = prior.overlay_output(id)?;
            if let Some(overlay) = overlay {
                let target = old
                    .or(owner.expected.overlay_output(id)?)
                    .expect("registered project overlay");
                overlay
                    .replace(&target, false)
                    .map_err(|error| target.overlay_error(error))?;
            } else if let Some(old) = old {
                let removed = old
                    .remove(None, &owner.publication, false)
                    .map_err(|error| old.overlay_error(error))?;
                if !removed {
                    return Err(old.overlay_conflict());
                }
            }
        }
        staged.replace(&old_spec, true)?;
        owner.state = State::Published;
        owner.prior_spec = None;
        owner.write(dir, false)
    })();
    result.map_err(|error| format!("{error}. {RECOVER}"))
}

fn clean_outputs(owner: &Owner, dry_run: bool) -> Result<(Vec<String>, bool)> {
    let mut issues = Vec::new();
    let mut incomplete = false;
    let mut remove = |output: Output, prior: Option<Output>| {
        let result = output.remove(prior.as_ref(), &owner.publication, dry_run);
        if output.label == "project overlay" && !matches!(result, Ok(true)) {
            incomplete = true;
            let error = match result {
                Err(error) => output.overlay_error(error),
                _ => output.overlay_conflict(),
            };
            issues.push(format!(
                "{error} Run: {} clean {}",
                owner.expected.command_prefix(),
                owner.profile
            ));
            return;
        }
        match result {
            Ok(true) => {}
            Ok(false) => issues.push(format!(
                "skipped replaced {}. Move the conflicting entry before applying.",
                output.label
            )),
            Err(error) => {
                incomplete = true;
                issues.push(format!("skipped {}: {error}", output.label));
            }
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
    for id in owner.expected.projects.keys() {
        let output = owner.expected.overlay_output(id)?.expect("indexed overlay");
        let old = prior
            .map(|(spec, _)| spec.overlay_output(id))
            .transpose()?
            .flatten();
        remove(output, old);
    }
    if let Some((spec, _)) = prior {
        for id in spec
            .projects
            .keys()
            .filter(|id| !owner.expected.projects.contains_key(*id))
        {
            remove(spec.overlay_output(id)?.expect("previous overlay"), None);
        }
    }
    Ok((issues, incomplete))
}

fn clean_project(dir: &Dir, owner: Owner, path: &Path, dry_run: bool) -> Result<()> {
    let mut spec = owner.expected.clone();
    if owner.state == State::Publishing {
        return Err(format!(
            "Profile publication is incomplete. Run: {} clean {}",
            spec.command_prefix(),
            spec.profile
        ));
    }
    let root = if let Some(project) = spec.projects.values().find(|project| project.root == path) {
        project.root.clone()
    } else {
        project::canonical(path, true)?
    };
    let id = project::id(&root);
    let Some(project) = spec.projects.get(&id) else {
        println!("No registration at project root {root:?}.");
        return Ok(());
    };
    if project.root != root {
        return Err("project ID collides with a different registered root".into());
    }
    inspect(&spec, Some(&owner))?;
    let output = spec.overlay_output(&id)?.expect("indexed overlay");
    if !output
        .remove(None, &owner.publication, true)
        .map_err(|error| output.overlay_error(error))?
    {
        return Err(output.overlay_conflict());
    }
    if dry_run {
        println!("Would unregister project {root:?}.");
    } else {
        spec.projects.remove(&id);
        let before = spec.plan.clone();
        update(dir, spec, owner, &before, Some(&id))?;
        println!("Unregistered project {root:?}.");
    }
    Ok(())
}

fn clean(config: &Path, command: &Command) -> Result<()> {
    let data = config::clean_data(config)?;
    let Some(dir) = lock(&data, &command.name, false, !command.dry_run)? else {
        println!("No registered Profile outputs to clean.");
        return Ok(());
    };
    let Some(mut owner) = Owner::read(&dir, &data, &command.name, Some(config))? else {
        println!("No registered Profile outputs to clean.");
        return Ok(());
    };
    if owner.state == State::Idle {
        println!("No registered Profile outputs to clean.");
        return Ok(());
    }
    if let Some(path) = &command.project {
        return clean_project(&dir, owner, path, command.dry_run);
    }
    if !command.dry_run {
        let root_unmatched = owner.root_id.is_some()
            && root_identity(&owner.expected.root).is_ok_and(|root| root != owner.root_id);
        if root_unmatched || owner.state == State::Published {
            if root_unmatched {
                owner.root_id = None;
            }
            owner.state = State::Publishing;
            owner.write(&dir, false)?;
        }
    }
    let (issues, incomplete) = clean_outputs(&owner, command.dry_run)?;
    if !command.dry_run && !incomplete {
        owner.finish_clean();
        owner.write(&dir, false)?;
    }
    if !issues.is_empty() {
        return Err(issues.join("\npryce: "));
    }
    if command.dry_run {
        println!(
            "Would clean matching registered outputs.\nLauncher: {:?}\nLocator: {:?}\nLaunch spec: {:?}",
            owner.expected.launcher,
            owner.expected.bin_dir.join(locator_name(&owner.profile)),
            owner.expected.spec_path()
        );
        let spec = &owner.expected;
        let prior_only = owner
            .prior_spec
            .iter()
            .flat_map(|(prior, _)| &prior.projects)
            .filter(|(id, _)| !spec.projects.contains_key(*id));
        for (id, project) in spec.projects.iter().chain(prior_only) {
            let root = &project.root;
            let path = project::path(&spec.data_dir, id, &spec.profile);
            println!("Project root: {root:?}\nManaged overlay path: {path:?}");
        }
    } else {
        println!("Cleaned registered Profile outputs.");
    }
    Ok(())
}

fn current_exe() -> Result<PathBuf> {
    env::current_exe().map_err(|e| fs::error("cannot resolve the current Pryce executable", e))
}

struct Desired {
    spec: Spec,
    before: Plan,
    repair: bool,
    project: Option<String>,
    project_issue: Option<String>,
    project_proxy: Option<String>,
    report: String,
}

impl Desired {
    fn resolve(
        mut spec: Spec,
        layers: config::Layers,
        owner: Option<&Owner>,
        path: Option<&Path>,
    ) -> Result<Self> {
        let empty = Plan::default();
        let last = owner.map(Owner::native_plan).transpose()?.unwrap_or(&empty);
        let (plan, report) = resolve::base(layers, &spec.config_dir, &spec.root, last)?;
        if let Some(owner) = owner {
            spec.generation.clone_from(&owner.expected.generation);
            spec.projects.clone_from(&owner.expected.projects);
        }
        if plan != *last {
            spec.generation = Some(fs::token());
        }
        spec.plan = plan;
        let mut desired = Self {
            spec,
            before: last.clone(),
            repair: owner.is_none_or(|owner| owner.state == State::Idle),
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

    fn resolve_project(&mut self, path: &Path) -> Result<()> {
        let spec = &mut self.spec;
        let root = project::canonical(path, false)?;
        let id = project::id(&root);
        let previous = spec.projects.get(&id);
        if previous.is_some_and(|project| project.root != root) {
            return Err("project ID collides with a different registered root".into());
        }
        let (mut overlay, sources) =
            resolve::overlay(&spec.config_dir, &spec.profile, &root, &id, &spec.plan)
                .map_err(|error| error.message)?;
        overlay.generation.clone_from(&spec.generation);
        self.project_proxy.clone_from(&overlay.proxy);
        let output = spec.overlay_output(&id)?.unwrap_or_else(|| Output {
            label: "project overlay",
            path: project::path(&spec.data_dir, &id, &spec.profile),
            expected: Expected::File(Vec::new()),
            id: None,
        });
        let found = output.check();
        let status = match found {
            Ok(Found::Absent) => "missing",
            Ok(Found::Matching) if previous.is_some_and(|project| project.overlay == overlay) => {
                "current"
            }
            Ok(Found::Matching) => "outdated",
            Ok(Found::Replaced) => {
                self.project_issue = Some(output.overlay_conflict());
                "unknown"
            }
            Err(error) => {
                self.project_issue = Some(output.overlay_error(error));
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

    fn check_native(&self) -> Result<()> {
        pi::model_change(&self.spec.root, &self.before, &self.spec.plan, self.repair)
            .map(|_| ())
            .map_err(|error| self.spec.native_error(error))
    }
}

fn show_sources(
    spec: &Spec,
    layers: config::Layers,
    path: Option<&Path>,
    report: &mut String,
) -> (&'static str, Option<String>) {
    let project = path
        .map(|path| {
            let root = project::canonical(path, false)?;
            let id = project::id(&root);
            report.push_str(&format!("Project ID: {id}\nProject root: {root:?}\n"));
            Ok((root, id))
        })
        .transpose();
    let (plan, sources) = match resolve::source(layers) {
        Ok(result) => result,
        Err(error) => return ("invalid", Some(error)),
    };
    report.push_str(&sources);
    match project {
        Ok(Some((root, id))) => {
            match resolve::overlay(&spec.config_dir, &spec.profile, &root, &id, &plan) {
                Ok((_, sources)) => report.push_str(&sources),
                Err(error) if error.unreadable => return ("unknown", Some(error.message)),
                Err(error) => return ("invalid", Some(error.message)),
            }
        }
        Ok(None) => {}
        Err(error) => return ("unknown", Some(error)),
    }
    ("valid", None)
}

fn show(
    spec: Spec,
    layers: config::Layers,
    recorded: Result<Option<Owner>>,
    explicit: bool,
    path: Option<&Path>,
) -> Result<()> {
    let previous = recorded.as_ref().ok().and_then(Option::as_ref);
    let inspected = recorded
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|_| inspect(&spec, previous));
    let mut source_report = String::new();
    // With failed inspection, use only source configuration. Ownership errors take priority.
    let (desired, config_status, source_issue) = match (&inspected, &recorded) {
        (Ok(_), _) => (
            Some(Desired::resolve(spec.clone(), layers, previous, path)?),
            "valid",
            None,
        ),
        (_, Ok(_)) => {
            let (status, issue) = show_sources(&spec, layers, path, &mut source_report);
            (None, status, issue)
        }
        _ => (None, "unknown", None),
    };
    let pi = tools::check_pi(&spec.executable, explicit);
    let native = desired
        .as_ref()
        .and_then(|desired| desired.check_native().err());
    let status = match &inspected {
        Ok(true) if native.is_some() => "unknown",
        Ok(true)
            if previous
                .zip(desired.as_ref())
                .is_some_and(|(owner, desired)| owner.expected.plan != desired.spec.plan) =>
        {
            "outdated"
        }
        Ok(true) => "current",
        Ok(false) => "missing",
        Err(_)
            if previous.is_some_and(|owner| {
                owner.state == State::Published && !owner.expected.same_paths(&spec)
            }) =>
        {
            "outdated"
        }
        Err(_) => "unknown",
    };
    let ready = if pi.is_ok() { "ready" } else { "unavailable" };
    let mut report = format!(
        "Profile: {}\nHost: pi\nConfig: {config_status}\nApplied: {status}\nPi: {ready}\nConfig directory: {:?}\nData directory: {:?}\nTools directory: {:?}\nBin directory: {:?}\nPi executable: {:?}\nNative root: {:?}\nLauncher: {:?}\nLocator: {:?}\nLaunch spec: {:?}",
        spec.profile,
        spec.config_dir,
        spec.data_dir,
        spec.tools_dir,
        spec.bin_dir,
        spec.executable,
        spec.root,
        spec.launcher,
        spec.bin_dir.join(locator_name(&spec.profile)),
        spec.spec_path(),
    );
    let sources = desired
        .as_ref()
        .map_or(source_report.as_str(), |desired| desired.report.as_str())
        .trim();
    if !sources.is_empty() {
        report.push('\n');
        report.push_str(sources);
    }
    let proxy_issue = desired.as_ref().and_then(|desired| {
        let plan = &desired.spec.plan;
        let choice = desired.project_proxy.as_deref().or(plan.proxy.as_deref());
        if choice.is_none() && plan.proxies.is_empty() {
            return None;
        }
        match proxy::show(&plan.proxies, choice) {
            Ok(status) => {
                report.push_str("\nProxy status: ");
                report.push_str(&status);
                None
            }
            Err(error) => Some(error),
        }
    });
    let project_issue = desired.and_then(|desired| desired.project_issue);
    let issues: Vec<_> = [
        inspected.err(),
        source_issue,
        pi.err(),
        native,
        project_issue,
        proxy_issue,
    ]
    .into_iter()
    .flatten()
    .collect();
    if issues.is_empty() {
        println!("{report}");
        return Ok(());
    }
    eprintln!("{report}");
    Err(issues.join("\npryce: "))
}

struct Apply {
    desired: Desired,
    published: bool,
    current: bool,
    installation: Option<(Proxies, Option<String>)>,
}

fn apply_preflight(
    spec: &Spec,
    layers: config::Layers,
    previous: Option<&Owner>,
    explicit: bool,
    command: &Command,
) -> Result<Apply> {
    let pi = tools::check_pi(&spec.executable, explicit);
    let needs_install = command.install && !explicit && pi.is_err();
    if needs_install {
        spec.check_install_paths()?;
    }
    let published = inspect(spec, previous)?;
    let installation = if needs_install {
        spec.installation(&layers)
    } else {
        pi.map(|()| None)
    };
    let desired = Desired::resolve(spec.clone(), layers, previous, command.project.as_deref())?;
    if let Some(error) = desired.project_issue {
        return Err(error);
    }
    desired.check_native()?;
    Ok(Apply {
        current: published && previous.is_some_and(|owner| owner.expected == desired.spec),
        desired,
        published,
        installation: installation?,
    })
}

pub fn manage(command: Command) -> Result<()> {
    let config_dir = config::config_dir(&command)?;
    match command.action {
        Action::Init => {
            config::init(&config_dir, &command.name)?;
            println!("Initialized Profile configuration in {config_dir:?}.");
            return Ok(());
        }
        Action::Clean => return clean(&config_dir, &command),
        _ => {}
    }
    let (spec, layers, explicit) = Spec::load(&config_dir, &command.name, current_exe()?)?;
    let dir = lock(&spec.data_dir, &spec.profile, false, false);
    let recorded = dir
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|dir| owner(dir.as_ref(), &spec));
    if command.action == Action::Show {
        return show(spec, layers, recorded, explicit, command.project.as_deref());
    }
    let apply = apply_preflight(&spec, layers, recorded?.as_ref(), explicit, &command)?;
    let needs_install = apply.installation.is_some();
    if command.dry_run && needs_install {
        println!("Would install Pi in the default tool directory.");
    }
    if apply.current && (!needs_install || command.dry_run) {
        print_resolution(&apply.desired.report);
        println!("Profile is already current.");
        return Ok(());
    }
    if command.dry_run {
        print_resolution(&apply.desired.report);
        println!(
            "Would publish Profile outputs.\nLauncher: {:?}\nLocator: {:?}\nLaunch spec: {:?}\nPi executable: {:?}\nNative root: {:?}",
            spec.launcher,
            spec.bin_dir.join(locator_name(&spec.profile)),
            spec.spec_path(),
            spec.executable,
            spec.root
        );
        return Ok(());
    }

    drop(dir);
    let dir =
        lock(&spec.data_dir, &spec.profile, true, true)?.expect("created Profile lock directory");
    let (refreshed, layers, explicit) = Spec::load(&config_dir, &command.name, spec.pryce.clone())?;
    if refreshed.data_dir != spec.data_dir || !refreshed.same_paths(&spec) {
        return Err(
            "Profile paths changed during apply. Retry with the intended configuration.".into(),
        );
    }
    let previous = owner(Some(&dir), &refreshed)?;
    let apply = apply_preflight(&refreshed, layers, previous.as_ref(), explicit, &command)?;
    if let Some((proxies, choice)) = apply.installation {
        tools::install(
            &refreshed.tools_dir,
            &refreshed.executable,
            &proxies,
            choice.as_deref(),
        )?;
    }
    print_resolution(&apply.desired.report);
    let Desired {
        spec,
        before,
        project,
        ..
    } = apply.desired;
    if apply.current {
        println!("Profile is already current.");
    } else {
        let launcher = spec.launcher.clone();
        if apply.published {
            update(
                &dir,
                spec,
                previous.expect("published Profile owner"),
                &before,
                project.as_deref(),
            )?;
            println!("Updated Profile plan for {launcher:?}.");
        } else {
            publish(&dir, spec, previous, &before, project.as_deref())?;
            println!("Published Profile launcher at {launcher:?}.");
        }
    }
    Ok(())
}

fn print_resolution(report: &str) {
    if !report.trim().is_empty() {
        println!("{}", report.trim());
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
    let output = spec.overlay_output(id)?.expect("indexed overlay");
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
        Ok(Found::Replaced) => Err(output.overlay_conflict()),
        Err(error) => Err(output.overlay_error(error)),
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
    let lock = lock(data, name, false, false)?
        .ok_or_else(|| format!("Profile ownership directory is missing. {RECOVER_OWNER}"))?;
    if read_locator(&bin, name)? != locator {
        return Err(format!("locator changed during launch. {RECOVER}"));
    }
    let owner = Owner::read(&lock, data, name, None)?
        .ok_or_else(|| format!("Profile ownership record is missing. {RECOVER_OWNER}"))?;
    if owner.state != State::Published {
        return Err(format!(
            "Profile publication is incomplete or inactive. {RECOVER}"
        ));
    }
    let compiled = open_dir(
        parent(&locator.spec),
        false,
        "cannot inspect launch spec directory",
    )?
    .ok_or_else(|| format!("launch spec directory is missing. {RECOVER}"))?;
    let spec: Spec = record(&compiled, "launch.json", "launch spec")?
        .ok_or_else(|| format!("launch spec is missing. {RECOVER}"))?;
    spec.validate(data, name)?;
    if spec != owner.expected || path != spec.launcher || spec.pryce != current_exe()? {
        return Err(format!(
            "launcher, launch spec and ownership record do not match. {RECOVER}"
        ));
    }
    inspect(&spec, Some(&owner))?;
    let explicit = spec.executable != spec.tools_dir.join("pi/current/bin/pi");
    tools::check_pi(&spec.executable, explicit).map_err(|error| {
        format!("{error} If changing the published path, clean the Profile before applying again.")
    })?;
    let mut host = process::Command::new(&spec.executable);
    let overlay = project_selection(&spec)?;
    pi::prepare(
        &mut host,
        &args,
        &spec.config_dir,
        &spec.root,
        &spec.plan,
        overlay.and_then(|overlay| overlay.selection.as_deref()),
    )
    .map_err(|error| spec.native_error(error))?;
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
