use crate::{
    Result, assets,
    fs::{self, Dir},
    proxy::Proxies,
    resolve::{Accounts, Catalog, Environment, ModelList, Settings},
    valid_name,
};
use serde::Deserialize;
use std::{
    env,
    ffi::OsString,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Init,
    Show,
    Apply,
    Clean,
}

pub struct Command {
    pub action: Action,
    pub name: String,
    pub config: Option<PathBuf>,
    pub project: Option<PathBuf>,
    pub dry_run: bool,
    pub install: bool,
    pub starter: bool,
}

impl Command {
    pub fn parse(args: &[OsString]) -> Option<Self> {
        let mut args = args.iter().peekable();
        let (mut config, mut project) = (None, None);
        if args.next_if(|arg| *arg == "--config-dir").is_some() {
            config = Some(config_arg(args.next()?)?);
        }
        let action = match args.next()?.to_str()? {
            "init" => Action::Init,
            "show" => Action::Show,
            "apply" => Action::Apply,
            "clean" => Action::Clean,
            _ => return None,
        };
        let (mut name, mut host, mut no_input, mut dry_run, mut install) =
            (None, false, false, false, false);
        let mut starter = false;
        while let Some(arg) = args.next() {
            match arg.to_str()? {
                "--config-dir" if config.is_none() => config = Some(config_arg(args.next()?)?),
                "--project" if action != Action::Init && project.is_none() => {
                    project = Some(config_arg(args.next()?)?)
                }
                "--dry-run" if matches!(action, Action::Apply | Action::Clean) && !dry_run => {
                    dry_run = true
                }
                "--no-input" if action == Action::Init && !no_input => no_input = true,
                "--starter" if action == Action::Init && !starter => starter = true,
                "--install" if action == Action::Apply && !install => install = true,
                "--host" if action == Action::Init && !host => {
                    if args.next()? != "pi" {
                        return None;
                    }
                    host = true;
                }
                candidate if name.is_none() && valid_name(candidate) => {
                    name = Some(candidate.to_owned())
                }
                _ => return None,
            }
        }
        if action == Action::Init && !host {
            return None;
        }
        Some(Self {
            action,
            name: name?,
            config,
            project,
            dry_run,
            install,
            starter,
        })
    }
}

fn config_arg(arg: &OsString) -> Option<PathBuf> {
    (!arg.is_empty() && !arg.as_encoded_bytes().starts_with(b"-")).then(|| arg.into())
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Global {
    pub common: Settings,
    pub hosts: Hosts<Settings>,
    pub models: Catalog,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Local {
    data_dir: Option<PathBuf>,
    tools_dir: Option<PathBuf>,
    bin_dir: Option<PathBuf>,
    pub common: Settings,
    pub hosts: Hosts<Pi>,
    pub models: Catalog,
    pub accounts: Accounts,
    pub env: Environment,
    pub unset_env: Vec<String>,
    pub proxies: Proxies,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hosts<T: Default> {
    pub pi: T,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pi {
    executable: Option<PathBuf>,
    pub model: Option<String>,
    pub models: Option<ModelList>,
    pub skills: Option<ModelList>,
    pub prompts: Option<ModelList>,
    pub rules: Option<ModelList>,
    pub proxy: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    host: String,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub models: Catalog,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileLocal {
    pub settings: Settings,
    pub models: Catalog,
    pub accounts: Accounts,
    pub env: Environment,
    pub unset_env: Vec<String>,
    pub proxies: Proxies,
}

pub struct Paths {
    pub data: PathBuf,
    pub tools: PathBuf,
    pub bin: PathBuf,
    pub pi: PathBuf,
    pub explicit_pi: bool,
}

fn home() -> Result<PathBuf> {
    env::var_os("HOME")
        .filter(|value| Path::new(value).is_absolute())
        .map(PathBuf::from)
        .ok_or_else(|| {
            "set HOME to an absolute path or configure the required directories explicitly".into()
        })
}

fn default_dir(xdg: &str, home_suffix: &str) -> Result<PathBuf> {
    let base = match env::var_os(xdg).filter(|value| Path::new(value).is_absolute()) {
        Some(value) => PathBuf::from(value),
        None => home()?.join(home_suffix),
    };
    normalize(&base.join("pryce"), xdg)
}

fn normalize(path: &Path, label: &str) -> Result<PathBuf> {
    fs::normalize(path).map_err(|e| {
        format!("{label}: {e}. Specify a direct path through existing directories for '..'.")
    })
}

fn resolve(path: &Path, base: &Path, label: &str) -> Result<PathBuf> {
    if path.as_os_str().is_empty() {
        return Err(format!("{label} must specify a nonempty path"));
    }
    let absolute = if let Ok(suffix) = path.strip_prefix("~") {
        home()?.join(suffix)
    } else if path.as_os_str().as_encoded_bytes().starts_with(b"~") {
        return Err(format!("{label} supports '~/' for the current user's home"));
    } else {
        base.join(path)
    };
    normalize(&absolute, label)
}

fn resolve_from_cwd(path: &Path, label: &str) -> Result<PathBuf> {
    let cwd = std::env::current_dir()
        .map_err(|e| fs::error("cannot resolve the working directory", e))?;
    resolve(path, &cwd, label)
}

pub fn config_dir(command: &Command) -> Result<PathBuf> {
    match command
        .config
        .clone()
        .or_else(|| env::var_os("PRYCE_CONFIG_DIR").map(PathBuf::from))
    {
        Some(path) => resolve_from_cwd(&path, "config directory"),
        None => default_dir("XDG_CONFIG_HOME", ".config"),
    }
}

fn data_dir(config: &Path, local: &Local) -> Result<PathBuf> {
    if let Some(path) = env::var_os("PRYCE_DATA_DIR") {
        return resolve_from_cwd(Path::new(&path), "PRYCE_DATA_DIR");
    }
    match local.data_dir.as_deref() {
        Some(path) => resolve(path, config, "data_dir"),
        None => default_dir("XDG_DATA_HOME", ".local/share"),
    }
}

pub fn read_toml<T: for<'de> Deserialize<'de>>(
    dir: &Path,
    name: &str,
    label: &str,
    supported: &str,
) -> Result<Option<T>> {
    let bytes = (|| {
        let Some(dir) = Dir::open(dir, false)? else {
            return Ok(None);
        };
        fs::read(&dir.entry(name))
    })()
    .map_err(|e| fs::error(label, e))?;
    bytes
        .map(|bytes| {
            let text = std::str::from_utf8(&bytes).ok();
            text.and_then(|text| toml::from_str(text).ok())
                .ok_or_else(|| {
                    format!("invalid or unsupported configuration in {label}. {supported}")
                })
        })
        .transpose()
}

fn local(config: &Path) -> Result<Local> {
    read_toml(
        config,
        "config.local.toml",
        "config.local.toml",
        "Check machine paths, [hosts.pi] executable, models, accounts, proxy and environment settings.",
    )
    .map(Option::unwrap_or_default)
}

pub fn clean_data(config: &Path) -> Result<PathBuf> {
    let local = if env::var_os("PRYCE_DATA_DIR").is_some() {
        Local::default()
    } else {
        local(config)?
    };
    data_dir(config, &local)
}

pub type Layers = (Global, Local, Profile, ProfileLocal);

pub fn layers(config: &Path, name: &str) -> Result<Layers> {
    let global = read_toml::<Global>(
        config,
        "config.toml",
        "config.toml",
        "Use [common], [hosts.pi] and [models] for shared settings.",
    )?
    .unwrap_or_default();
    let local = local(config)?;
    let profiles = config.join("profiles");
    let profile: Profile = read_toml(&profiles, &format!("{name}.toml"), "Profile TOML",
        "Set host = \"pi\" and check [settings] and [models].")?
        .ok_or("Profile configuration is missing. Run 'pryce init <profile> --host pi' with the selected config directory.")?;
    if profile.host != "pi" {
        return Err("unsupported Profile host. Set host = \"pi\" in the Profile TOML.".into());
    }
    let profile_local = read_toml::<ProfileLocal>(
        &profiles,
        &format!("{name}.local.toml"),
        "Profile local TOML",
        "Check [settings], [models], [accounts], proxy and environment settings.",
    )?
    .unwrap_or_default();
    Ok((global, local, profile, profile_local))
}

pub fn paths(config: &Path, local: &Local) -> Result<Paths> {
    let data = data_dir(config, local)?;
    let tools = match local.tools_dir.as_deref() {
        Some(path) => resolve(path, config, "tools_dir")?,
        None => data.join("tools"),
    };
    let bin = match local.bin_dir.as_deref() {
        Some(path) => resolve(path, config, "bin_dir")?,
        None => normalize(&home()?.join(".local/bin"), "default bin directory")?,
    };
    let executable = local.hosts.pi.executable.as_deref();
    let explicit_pi = executable.is_some();
    let pi = match executable {
        Some(path) => resolve(path, config, "[hosts.pi] executable")?,
        None => tools.join("pi/current/bin/pi"),
    };
    Ok(Paths {
        data,
        tools,
        bin,
        pi,
        explicit_pi,
    })
}

pub fn init(config: &Path, name: &str, starter: bool) -> Result<()> {
    const SELECTION: &str = "[common]\nskills = [\"env-audit\", \"configure-env\"]\nplaybooks = [\"orchestrators/t3-code\"]\n";
    let shared = if starter {
        SELECTION
    } else {
        "# Pryce shared configuration.\n"
    };
    let init = || {
        let dir = Dir::open(config, true)?.expect("created config directory");
        let profiles =
            Dir::open(&config.join("profiles"), true)?.expect("created profiles directory");
        if starter {
            assets::starter(config)?;
        }
        for (parent, name, contents) in [
            (&dir, "config.toml", shared),
            (
                &dir,
                "config.local.toml",
                "# Machine-local settings for Pryce.\n# data_dir = \"data\"\n# tools_dir = \"tools\"\n# bin_dir = \"bin\"\n\n# [hosts.pi]\n# executable = \"tools/pi/current/bin/pi\"\n",
            ),
            (
                &dir,
                ".gitignore",
                "*.local.toml\n*.local.md\nsecrets.toml\nprojects/\nroots/\nauth.json\nsessions/\n",
            ),
            (&profiles, &format!("{name}.toml"), "host = \"pi\"\n"),
        ] {
            match fs::write_new(&parent.entry(name), contents.as_bytes()) {
                Ok(()) => parent.sync()?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    if starter && name == "config.toml" {
                        println!(
                            "To enable the Starter, merge these selections into config.toml.\n{SELECTION}"
                        );
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    };
    init().map_err(|e| fs::error("cannot initialize configuration", e))
}
