use crate::{
    fs::{self, Contents, Dir, Identity},
    proxy::{self, Proxies},
    report::{Checked, Reason},
};
use std::{
    env, io,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

pub fn check_pi(path: &Path, explicit: bool) -> Checked<()> {
    let remedy = if explicit {
        "Set [hosts.pi] executable in config.local.toml to an executable Pi file."
    } else {
        "Put an executable Pi file at tools_dir/pi/current/bin/pi or set [hosts.pi] executable in config.local.toml."
    };
    let pi = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .filter(|_| fs::executable(path))
        .ok_or_else(|| {
            Reason::PiUnavailable.err(format!(
                "Pi executable is missing or cannot be executed at {:?}. {remedy}",
                path
            ))
        })?;
    let this = std::fs::metadata("/proc/self/exe")
        .map_err(|e| Reason::OperationFailed.io("cannot identify the running Pryce binary", e))?;
    if Identity::from(&pi) == Identity::from(&this) {
        return Err(Reason::PiUnavailable.err(format!(
            "selected Pi executable at {:?} points back to Pryce. {remedy}",
            path
        )));
    }
    Ok(())
}

fn empty_current(dir: &Dir) -> Checked<()> {
    if fs::optional(std::fs::symlink_metadata(dir.entry("current")))
        .map_err(|e| Reason::InstallTool.io("cannot inspect tool current", e))?
        .is_some()
    {
        return Err(Reason::InstallTool.err("Pi current is occupied without a usable executable. Repair it or move it aside before retrying --install."));
    }
    Ok(())
}

pub fn preflight(tools: &Path, pi: &Path) -> Checked<bool> {
    if let Some(dir) = Dir::open(&tools.join("pi"), false)
        .map_err(|e| Reason::InstallTool.io("cannot inspect tool directory. Check tools_dir", e))?
        && let Err(error) = empty_current(&dir)
    {
        return check_pi(pi, false).map(|()| false).map_err(|_| error);
    }
    Ok(true)
}

struct Workspace {
    path: PathBuf,
    id: Identity,
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if unchanged_dir(&self.path, self.id) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

fn unchanged_dir(path: &Path, id: Identity) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_dir() && Identity::from(&metadata) == id)
}

// Follow the entry's relative links before renaming the prefix, keeping every hop inside it.
fn relocatable(prefix: &Path, entry: &Path, remaining: u8) -> bool {
    let mut parts = entry.components();
    let mut path = prefix.to_path_buf();
    while let Some(part) = parts.next() {
        match part {
            Component::CurDir => continue,
            Component::ParentDir if path != prefix => {
                path.pop();
                continue;
            }
            Component::Normal(name) => path.push(name),
            _ => return false,
        }
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            return false;
        };
        if metadata.is_symlink() {
            let Ok(target) = std::fs::read_link(&path) else {
                return false;
            };
            path.pop();
            return remaining > 0
                && target.is_relative()
                && relocatable(
                    prefix,
                    &path
                        .strip_prefix(prefix)
                        .unwrap()
                        .join(target)
                        .join(parts.as_path()),
                    remaining - 1,
                );
        }
    }
    true
}

pub fn install(tools: &Path, pi: &Path, proxies: &Proxies, choice: Option<&str>) -> Checked<bool> {
    let path = tools.join("pi");
    let open_error = |e: io::Error| {
        Reason::InstallTool.io("cannot open or lock tool directory. Check tools_dir", e)
    };
    let dir = Dir::open(&path, true)
        .map_err(open_error)?
        .expect("created tool directory");
    dir.lock(true).map_err(open_error)?;
    if check_pi(pi, false).is_ok() {
        return Ok(false);
    }
    empty_current(&dir)?;
    let stage = dir.entry(format!(".pryce-{}-npm", fs::token()));
    let setup_error =
        |e| Reason::InstallTool.io("cannot prepare private npm directories. Check tools_dir", e);
    let id = Contents::Directory.create(&stage).map_err(setup_error)?;
    let workspace = Workspace { path: stage, id };
    let work = std::fs::canonicalize(&workspace.path).map_err(setup_error)?;
    let prefix = work.join("prefix");
    let prefix_id = Contents::Directory
        .create(&workspace.path.join("prefix"))
        .map_err(setup_error)?;
    for name in ["home", "cache", "tmp", "work"] {
        fs::mkdir(&workspace.path.join(name)).map_err(setup_error)?;
    }
    for name in ["user.npmrc", "global.npmrc"] {
        fs::write_new(&workspace.path.join(name), b"").map_err(setup_error)?;
    }
    let cwd = env::current_dir().map_err(setup_error)?;
    let path_env = env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let path_env = env::join_paths(env::split_paths(&path_env).map(|entry| cwd.join(entry)))
        .map_err(|_| {
            Reason::InstallTool
                .err("cannot resolve PATH for isolated npm. Use absolute PATH entries.")
        })?;
    let mut npm = Command::new("npm");
    npm.env_clear()
        .env("PATH", path_env)
        .env("HOME", work.join("home"))
        .env("TMPDIR", work.join("tmp"))
        .env("NPM_CONFIG_CACHE", work.join("cache"))
        .env("NPM_CONFIG_USERCONFIG", work.join("user.npmrc"))
        .env("NPM_CONFIG_GLOBALCONFIG", work.join("global.npmrc"))
        .env("NPM_CONFIG_AUDIT", "false")
        .env("NPM_CONFIG_FUND", "false")
        .env("NPM_CONFIG_UPDATE_NOTIFIER", "false")
        .current_dir(work.join("work"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args(["install", "--global", "--ignore-scripts", "--prefix"])
        .arg(&prefix)
        .args([
            "--registry=https://registry.npmjs.org/",
            "@earendil-works/pi-coding-agent",
        ]);
    proxy::configure(&mut npm, proxies, choice, true)
        .map_err(|error| Reason::InstallProxy.err(error))?;
    if !npm.status().is_ok_and(|status| status.success()) {
        return Err(Reason::InstallTool.err("isolated npm installation failed. Check npm and Node on PATH and the global proxy policy."));
    }
    let entry = Path::new("bin/pi");
    if !unchanged_dir(&work, id)
        || !unchanged_dir(&workspace.path.join("prefix"), prefix_id)
        || !relocatable(&prefix, entry, 40)
        || check_pi(&prefix.join(entry), false).is_err()
    {
        return Err(Reason::InstallTool.err("npm did not produce a usable Pi executable inside the private prefix. Check npm and retry --install."));
    }
    let dir_id = Identity::from(&std::fs::metadata(dir.entry(".")).map_err(setup_error)?);
    if !unchanged_dir(&path, dir_id) {
        return Err(Reason::InstallTool
            .err("tool directory changed during installation. Check tools_dir and retry."));
    }
    fs::publish_file(&workspace.path.join("prefix"), &dir.entry("current"))
        .and_then(|()| dir.sync())
        .map(|()| true)
        .map_err(|e| {
            Reason::InstallTool.io(
                "cannot publish Pi current. Check tools_dir and preserve any existing current entry",
                e,
            )
        })
}
