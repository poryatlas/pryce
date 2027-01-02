use crate::{
    assets,
    fs::{self, Dir},
    proxy::Proxies,
    report::{Checked, IoReason, OrFail, Reason, Report},
    resolve::{Accounts, Catalog, Environment, ModelList, Settings},
    valid_name,
};
use serde::{Deserialize, de::DeserializeOwned};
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

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Show => "show",
            Self::Apply => "apply",
            Self::Clean => "clean",
        }
    }
}

pub struct Command {
    pub action: Action,
    pub name: String,
    pub config: Option<PathBuf>,
    pub project: Option<PathBuf>,
    pub dry_run: bool,
    pub install: bool,
    pub starter: bool,
    pub restore: bool,
}

impl Command {
    pub fn parse(args: &[OsString]) -> (Option<Self>, &'static str, bool, bool) {
        use Action::*;
        let mut action = None;
        let mut dry_run = false;
        let json_output = args.iter().any(|arg| arg == "--json");
        let path_arg = |arg: &OsString| {
            (!arg.is_empty() && !arg.as_encoded_bytes().starts_with(b"-"))
                .then(|| PathBuf::from(arg))
        };
        let mut parse = || {
            let mut iter = args.iter();
            let (mut config, mut project, mut name) = (None, None, None);
            let (mut json, mut host, mut no_input, mut install, mut starter, mut restore) =
                (false, false, false, false, false, false);
            while let Some(arg) = iter.next() {
                let arg = arg.to_str()?;
                match arg {
                    "--config-dir" if config.is_none() => config = Some(path_arg(iter.next()?)?),
                    "--json" if !json => json = true,
                    _ if action.is_none() => {
                        action = Some(match arg {
                            "show" => Show,
                            "init" => Init,
                            "apply" => Apply,
                            "clean" => Clean,
                            _ => return None,
                        });
                    }
                    "--project" if action != Some(Init) && project.is_none() => {
                        project = Some(path_arg(iter.next()?)?)
                    }
                    "--dry-run" if matches!(action, Some(Apply | Clean)) && !dry_run => {
                        dry_run = true
                    }
                    "--no-input" if action == Some(Init) && !no_input => no_input = true,
                    "--starter" if action == Some(Init) && !starter => starter = true,
                    "--install" if action == Some(Apply) && !install => install = true,
                    "--restore" if action == Some(Apply) && !restore => restore = true,
                    "--host" if action == Some(Init) && !host && iter.next()? == "pi" => {
                        host = true
                    }
                    candidate if name.is_none() && valid_name(candidate) => {
                        name = Some(candidate.to_owned())
                    }
                    _ => return None,
                }
            }
            let selected = action.unwrap_or(Show);
            if (selected == Init && !host)
                || (name.is_none() && (selected != Show || project.is_some()))
                || (restore && (install || project.is_some()))
            {
                return None;
            }
            Some(Self {
                action: selected,
                name: name.unwrap_or_default(),
                config,
                project,
                dry_run,
                install,
                starter,
                restore,
            })
        };
        let command = parse();
        (
            command,
            action.map_or("unknown", Action::label),
            dry_run,
            json_output,
        )
    }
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

fn home() -> Checked<PathBuf> {
    env::var_os("HOME")
        .filter(|value| Path::new(value).is_absolute())
        .map(PathBuf::from)
        .or_fail(
            Reason::ConfigPath,
            "set HOME to an absolute path or configure the required directories explicitly",
        )
}

fn default_dir(xdg: &str, suffix: &str) -> Checked<PathBuf> {
    let base = match env::var_os(xdg).filter(|value| Path::new(value).is_absolute()) {
        Some(value) => PathBuf::from(value),
        None => home()?.join(suffix),
    };
    normalize(&base.join("pryce"), xdg)
}

fn normalize(path: &Path, label: &str) -> Checked<PathBuf> {
    fs::normalize(path).map_err(|e| {
        Reason::ConfigPath.err(format!(
            "{label}: {e}. Specify a direct path through existing directories for '..'."
        ))
    })
}

fn resolve(path: &Path, base: &Path, label: &str) -> Checked<PathBuf> {
    if path.as_os_str().is_empty() {
        return Reason::ConfigPath.fail(format!("{label} must specify a nonempty path"));
    }
    let absolute = if let Ok(suffix) = path.strip_prefix("~") {
        home()?.join(suffix)
    } else if path.as_os_str().as_encoded_bytes().starts_with(b"~") {
        return Reason::ConfigPath
            .fail(format!("{label} supports '~/' for the current user's home"));
    } else {
        base.join(path)
    };
    normalize(&absolute, label)
}

fn from_cwd(path: &Path, label: &str) -> Checked<PathBuf> {
    let cwd = env::current_dir().io_err(
        Reason::OperationFailed,
        "cannot resolve the working directory",
    )?;
    resolve(path, &cwd, label)
}

pub fn config_dir(command: &Command) -> Checked<PathBuf> {
    match command
        .config
        .clone()
        .or_else(|| env::var_os("PRYCE_CONFIG_DIR").map(PathBuf::from))
    {
        Some(path) => from_cwd(&path, "config directory"),
        None => default_dir("XDG_CONFIG_HOME", ".config"),
    }
}

fn data_dir(config: &Path, local: &Local) -> Checked<PathBuf> {
    if let Some(path) = env::var_os("PRYCE_DATA_DIR") {
        return from_cwd(Path::new(&path), "PRYCE_DATA_DIR");
    }
    match local.data_dir.as_deref() {
        Some(path) => resolve(path, config, "data_dir"),
        None => default_dir("XDG_DATA_HOME", ".local/share"),
    }
}

pub fn read_toml<T: DeserializeOwned>(
    dir: &Path,
    name: &str,
    label: &str,
    hint: &str,
) -> Checked<Option<T>> {
    let Some(dir) = Dir::open(dir, false).io_err(Reason::ConfigUnreadable, label)? else {
        return Ok(None);
    };
    let Some(bytes) = fs::read(&dir.entry(name)).io_err(Reason::ConfigUnreadable, label)? else {
        return Ok(None);
    };
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|text| toml::from_str(text).ok())
        .map(Some)
        .or_fail(
            Reason::ConfigInvalid,
            format!("invalid or unsupported configuration in {label}. {hint}"),
        )
}

fn local(config: &Path) -> Checked<Local> {
    let hint = "Check machine paths, [hosts.pi] executable, models, accounts, proxy and environment settings.";
    read_toml(config, "config.local.toml", "config.local.toml", hint).map(Option::unwrap_or_default)
}

pub fn diagnostic_paths(config: &Path) -> Checked<Paths> {
    paths(config, &local(config)?)
}

pub fn clean_data(config: &Path) -> Checked<PathBuf> {
    let local = if env::var_os("PRYCE_DATA_DIR").is_some() {
        Local::default()
    } else {
        local(config)?
    };
    data_dir(config, &local)
}

pub type Layers = (Global, Local, Profile, ProfileLocal);

pub fn layers(config: &Path, name: &str) -> Checked<Layers> {
    let global = read_toml::<Global>(
        config,
        "config.toml",
        "config.toml",
        "Use [common], [hosts.pi] and [models] for shared settings.",
    )?
    .unwrap_or_default();
    let local = local(config)?;
    let profiles = config.join("profiles");
    let profile: Profile = read_toml(&profiles, &format!("{name}.toml"), "Profile TOML", "Set host = \"pi\" and check [settings] and [models].")?
        .or_fail(Reason::ProfileMissing, "Profile configuration is missing. Run 'pryce init <profile> --host pi' with the selected config directory.")?;
    if profile.host != "pi" {
        return Reason::ConfigInvalid
            .fail("unsupported Profile host. Set host = \"pi\" in the Profile TOML.");
    }
    let hint = "Check [settings], [models], [accounts], proxy and environment settings.";
    let profile_local = read_toml::<ProfileLocal>(
        &profiles,
        &format!("{name}.local.toml"),
        "Profile local TOML",
        hint,
    )?
    .unwrap_or_default();
    Ok((global, local, profile, profile_local))
}

pub fn paths(config: &Path, local: &Local) -> Checked<Paths> {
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
    let pi = match executable {
        Some(path) => resolve(path, config, "[hosts.pi] executable")?,
        None => tools.join("pi/current/bin/pi"),
    };
    Ok(Paths {
        data,
        tools,
        bin,
        pi,
        explicit_pi: executable.is_some(),
    })
}

pub fn init(config: &Path, name: &str, starter: bool, report: &mut Report) -> Checked<()> {
    const STARTER: &str = "[common]\nskills = [\"env-audit\", \"configure-env\"]\nplaybooks = [\"orchestrators/t3-code\"]\n";
    let shared = if starter {
        STARTER
    } else {
        "# Pryce shared configuration.\n"
    };
    (|| {
        let dir = Dir::open(config, true)?.expect("created config directory");
        let profiles =
            Dir::open(&config.join("profiles"), true)?.expect("created profiles directory");
        if starter {
            assets::starter(config)?;
        }
        let profile = format!("{name}.toml");
        for (parent, file, body) in [
            (&dir, "config.toml", shared),
            (&dir, "config.local.toml", "# Machine-local settings for Pryce.\n# data_dir = \"data\"\n# tools_dir = \"tools\"\n# bin_dir = \"bin\"\n\n# [hosts.pi]\n# executable = \"tools/pi/current/bin/pi\"\n"),
            (&dir, ".gitignore", "*.local.toml\n*.local.md\nsecrets.toml\nprojects/\nroots/\nauth.json\nsessions/\n"),
            (&profiles, profile.as_str(), "host = \"pi\"\n"),
        ] {
            match fs::write_new(&parent.entry(file), body.as_bytes()) {
                Ok(()) => parent.sync()?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                    if starter && file == "config.toml" {
                        report.line(format_args!("To enable the Starter, merge these selections into config.toml.\n{STARTER}"));
                        report.set("starter_merge", true);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    })()
    .io_err(Reason::OperationFailed, "cannot initialize configuration")
}
