use crate::{
    Result,
    config::{self, Action, Command},
    fs::{self, Contents, Dir, Identity},
    valid_name,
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
}

fn owner_dir(data: &Path, name: &str) -> PathBuf {
    data.join("profiles").join(name)
}

fn spec_path(data: &Path, name: &str) -> PathBuf {
    data.join("compiled/profiles")
        .join(name)
        .join("launch.json")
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

impl Spec {
    fn new(config_dir: PathBuf, profile: String, paths: config::Paths, pryce: PathBuf) -> Self {
        Self {
            version: VERSION,
            host: "pi".into(),
            root: paths.data.join("roots").join(&profile),
            launcher: paths.bin.join(&profile),
            profile,
            config_dir,
            data_dir: paths.data,
            tools_dir: paths.tools,
            bin_dir: paths.bin,
            executable: paths.pi,
            pryce,
        }
    }

    fn spec_path(&self) -> PathBuf {
        spec_path(&self.data_dir, &self.profile)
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
        for reserved in ["roots", "compiled", "profiles"] {
            let reserved = data.join(reserved);
            if self.launcher.starts_with(&reserved) {
                return Err(
                    "launcher path overlaps Pryce state. Set bin_dir to a separate directory."
                        .into(),
                );
            }
        }
        if self.config_dir.starts_with(data.join("roots")) {
            return Err(
                "config directory overlaps native roots. Choose a separate config directory."
                    .into(),
            );
        }
        Ok(())
    }

    fn outputs(&self, ids: OutputIds) -> Result<[Output; 3]> {
        Ok([
            Output {
                label: "launch spec",
                path: self.spec_path(),
                expected: Expected::File(json(self)?),
                id: ids.spec,
            },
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
        if !fs::valid_token(&owner.publication) {
            return Err("invalid publication identifier in ownership record".into());
        }
        Ok(Some(owner))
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

    fn remove(&self, token: &str, dry_run: bool) -> Result<bool> {
        let Some(dir) = open_dir(parent(&self.path), false, self.label)? else {
            return Ok(true);
        };
        let remove = || {
            let mut safe = true;
            for (path, staged) in [
                (entry(&dir, &self.path), false),
                (dir.entry(self.stage_name(token)), true),
            ] {
                match self.check_at(&path, staged)? {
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

fn check_pi(spec: &Spec, explicit: bool) -> Result<()> {
    let remedy = if explicit {
        "Set [hosts.pi] executable in config.local.toml to an executable Pi file."
    } else {
        "Put an executable Pi file at tools_dir/pi/current/bin/pi or set [hosts.pi] executable in config.local.toml."
    };
    let pi = std::fs::metadata(&spec.executable)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .filter(|_| fs::executable(&spec.executable))
        .ok_or_else(|| {
            format!(
                "Pi executable is missing or cannot be executed at {:?}. {remedy}",
                spec.executable
            )
        })?;
    let this = std::fs::metadata("/proc/self/exe")
        .map_err(|e| fs::error("cannot identify the running Pryce binary", e))?;
    if Identity::from(&pi) == Identity::from(&this) {
        return Err(format!(
            "selected Pi executable at {:?} points back to Pryce. {remedy}",
            spec.executable
        ));
    }
    Ok(())
}

fn inspect(spec: &Spec, owner: Option<&Owner>) -> Result<bool> {
    if let Some(owner) = owner {
        match owner.state {
            State::Publishing => {
                return Err(format!("Profile publication is incomplete. {RECOVER}"));
            }
            State::Published if owner.expected != *spec => {
                return Err(format!(
                    "published Profile configuration changed. {RECOVER}"
                ));
            }
            _ => {}
        }
    }
    let root = root_identity(&spec.root)?;
    if root.is_some() && root != owner.and_then(|owner| owner.root_id) {
        return Err("native root already exists outside this ownership record. Choose a separate Profile name or data directory.".into());
    }
    let published = owner.is_some_and(|owner| owner.state == State::Published);
    if published && root.is_none() {
        return Err(format!("published native root is missing. {RECOVER}"));
    }
    let ids = owner
        .filter(|_| published)
        .map(|owner| owner.outputs)
        .unwrap_or_default();
    for output in spec.outputs(ids)? {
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

fn publish(dir: &Dir, spec: Spec, previous: Option<Owner>) -> Result<()> {
    let outputs = spec.outputs(OutputIds::default())?;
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
        expected: spec,
        root_id: owned_root,
        outputs: OutputIds::default(),
        publication: fs::token(),
    };
    owner.write(dir, previous.is_none())?;

    // Keep the staged inode allocated until its pending identity is cleared on disk.
    let mut pending_root = None;
    let result = (|| {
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
        let stage = |output: &Output| {
            let dir = open_dir(parent(&output.path), true, output.label)?
                .expect("created output directory");
            Staged::new(
                dir,
                output.stage_name(&owner.publication),
                output.contents(),
                false,
            )
            .map_err(|e| fs::error(output.label, e))
        };
        let staged = [
            stage(&outputs[0])?,
            stage(&outputs[1])?,
            stage(&outputs[2])?,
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
        for output in owner.expected.outputs(owner.outputs)? {
            match output.remove(&owner.publication, false) {
                Ok(_) => {}
                Err(_) => recovered = false,
            }
        }
        if recovered {
            owner.state = State::Idle;
            recovered = owner.write(dir, false).is_ok();
        }
        return if recovered {
            Err(error)
        } else {
            Err(format!("{error}. {RECOVER}"))
        };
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
    let outputs = owner.expected.outputs(owner.outputs)?;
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
    let mut issues = Vec::new();
    let mut incomplete = false;
    for output in outputs {
        match output.remove(&owner.publication, command.dry_run) {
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
    }
    if !command.dry_run && !incomplete {
        owner.state = State::Idle;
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
    } else {
        println!("Cleaned registered Profile outputs.");
    }
    Ok(())
}

fn current_exe() -> Result<PathBuf> {
    env::current_exe().map_err(|e| fs::error("cannot resolve the current Pryce executable", e))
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
    let paths = config::load(&config_dir, &command.name)?;
    let explicit = paths.explicit_pi;
    let spec = Spec::new(config_dir, command.name, paths, current_exe()?);
    spec.validate(&spec.data_dir, &spec.profile)?;

    let dir = lock(&spec.data_dir, &spec.profile, false, false)?;
    let recorded = owner(dir.as_ref(), &spec);
    let inspected = recorded
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|owner| inspect(&spec, owner.as_ref()));
    let pi = check_pi(&spec, explicit);
    if command.action == Action::Show {
        let status = match &inspected {
            Ok(true) => "current",
            Ok(false) => "missing",
            Err(_)
                if recorded
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .is_some_and(|owner| {
                        owner.state == State::Published && owner.expected != spec
                    }) =>
            {
                "outdated"
            }
            Err(_) => "unknown",
        };
        let ready = if pi.is_ok() { "ready" } else { "unavailable" };
        let report = format!(
            "Profile: {}\nHost: pi\nConfig: valid\nApplied: {status}\nPi: {ready}\nConfig directory: {:?}\nData directory: {:?}\nTools directory: {:?}\nBin directory: {:?}\nPi executable: {:?}\nNative root: {:?}\nLauncher: {:?}\nLocator: {:?}\nLaunch spec: {:?}",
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
        let issues: Vec<_> = [inspected.err(), pi.err()].into_iter().flatten().collect();
        if issues.is_empty() {
            println!("{report}");
            return Ok(());
        }
        eprintln!("{report}");
        return Err(issues.join("\npryce: "));
    }
    let current = inspected?;
    pi?;
    if current {
        println!("Profile is already current.");
    } else if command.dry_run {
        println!(
            "Would publish Profile outputs.\nLauncher: {:?}\nLocator: {:?}\nLaunch spec: {:?}\nPi executable: {:?}\nNative root: {:?}",
            spec.launcher,
            spec.bin_dir.join(locator_name(&spec.profile)),
            spec.spec_path(),
            spec.executable,
            spec.root
        );
    } else {
        drop(dir);
        let dir = lock(&spec.data_dir, &spec.profile, true, true)?
            .expect("created Profile lock directory");
        let previous = owner(Some(&dir), &spec)?;
        if inspect(&spec, previous.as_ref())? {
            println!("Profile is already current.");
        } else {
            check_pi(&spec, explicit)?;
            let launcher = spec.launcher.clone();
            publish(&dir, spec, previous)?;
            println!("Published Profile launcher at {launcher:?}.");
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
    check_pi(&spec, explicit).map_err(|error| {
        format!("{error} If changing the published path, clean the Profile before applying again.")
    })?;
    // The lock's close-on-exec descriptor protects validation through process handoff.
    let error = process::Command::new(&spec.executable)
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
