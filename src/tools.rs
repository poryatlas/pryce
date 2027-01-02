use crate::{
    fs::{self, Contents, Dir, Identity},
    proxy::{self, Proxies},
    report::{
        Checked, IoReason, MapReason, OrFail,
        Reason::{InstallProxy, InstallTool, OperationFailed, PiUnavailable},
    },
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
        .filter(|metadata| metadata.is_file() && fs::executable(path))
        .or_fail(
            PiUnavailable,
            format!("Pi executable is missing or cannot be executed at {path:?}. {remedy}"),
        )?;
    let this = std::fs::metadata("/proc/self/exe")
        .io_err(OperationFailed, "cannot identify the running Pryce binary")?;
    if Identity::from(&pi) == Identity::from(&this) {
        return PiUnavailable.fail(format!(
            "selected Pi executable at {path:?} points back to Pryce. {remedy}"
        ));
    }
    Ok(())
}

fn empty_current(dir: &Dir) -> Checked<()> {
    if fs::optional(std::fs::symlink_metadata(dir.entry("current")))
        .io_err(InstallTool, "cannot inspect tool current")?
        .is_some()
    {
        return InstallTool.fail("Pi current is occupied without a usable executable. Repair it or move it aside before retrying --install.");
    }
    Ok(())
}

pub fn preflight(tools: &Path, pi: &Path) -> Checked<bool> {
    if let Some(dir) = Dir::open(&tools.join("pi"), false).io_err(
        InstallTool,
        "cannot inspect tool directory. Check tools_dir",
    )? && let Err(e) = empty_current(&dir)
    {
        return check_pi(pi, false).map(|()| false).map_err(|_| e);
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
            let next = path
                .strip_prefix(prefix)
                .unwrap()
                .join(&target)
                .join(parts.as_path());
            return remaining > 0
                && target.is_relative()
                && relocatable(prefix, &next, remaining - 1);
        }
    }
    true
}

pub fn install(tools: &Path, pi: &Path, proxies: &Proxies, choice: Option<&str>) -> Checked<bool> {
    let path = tools.join("pi");
    let dir = (|| -> io::Result<Dir> {
        let dir = Dir::open(&path, true)?.expect("created tool directory");
        dir.lock(true)?;
        Ok(dir)
    })()
    .io_err(
        InstallTool,
        "cannot open or lock tool directory. Check tools_dir",
    )?;
    if check_pi(pi, false).is_ok() {
        return Ok(false);
    }
    empty_current(&dir)?;
    let setup_msg = "cannot prepare private npm directories. Check tools_dir";
    let (workspace, work, prefix, prefix_id, cwd) = (|| -> io::Result<_> {
        let stage = dir.entry(format!(".pryce-{}-npm", fs::token()));
        let workspace = Workspace {
            id: Contents::Directory.create(&stage)?,
            path: stage,
        };
        let work = std::fs::canonicalize(&workspace.path)?;
        let prefix = work.join("prefix");
        let prefix_id = Contents::Directory.create(&workspace.path.join("prefix"))?;
        for name in ["home", "cache", "tmp", "work"] {
            fs::mkdir(&workspace.path.join(name))?;
        }
        for name in ["user.npmrc", "global.npmrc"] {
            fs::write_new(&workspace.path.join(name), b"")?;
        }
        Ok((workspace, work, prefix, prefix_id, env::current_dir()?))
    })()
    .io_err(InstallTool, setup_msg)?;
    let path_env = env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let path_env = env::join_paths(env::split_paths(&path_env).map(|entry| cwd.join(entry)))
        .ok()
        .or_fail(
            InstallTool,
            "cannot resolve PATH for isolated npm. Use absolute PATH entries.",
        )?;
    let mut npm = Command::new("npm");
    npm.env_clear()
        .env("PATH", path_env)
        .envs([
            ("HOME", work.join("home")),
            ("TMPDIR", work.join("tmp")),
            ("NPM_CONFIG_CACHE", work.join("cache")),
            ("NPM_CONFIG_USERCONFIG", work.join("user.npmrc")),
            ("NPM_CONFIG_GLOBALCONFIG", work.join("global.npmrc")),
        ])
        .envs([
            ("NPM_CONFIG_AUDIT", "false"),
            ("NPM_CONFIG_FUND", "false"),
            ("NPM_CONFIG_UPDATE_NOTIFIER", "false"),
        ])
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
    proxy::configure(&mut npm, proxies, choice, true).reason(InstallProxy)?;
    if !npm.status().is_ok_and(|status| status.success()) {
        return InstallTool.fail("isolated npm installation failed. Check npm and Node on PATH and the global proxy policy.");
    }
    let entry = Path::new("bin/pi");
    if !unchanged_dir(&work, workspace.id)
        || !unchanged_dir(&workspace.path.join("prefix"), prefix_id)
        || !relocatable(&prefix, entry, 40)
        || check_pi(&prefix.join(entry), false).is_err()
    {
        return InstallTool.fail("npm did not produce a usable Pi executable inside the private prefix. Check npm and retry --install.");
    }
    let dir_id = Identity::from(&std::fs::metadata(dir.entry(".")).io_err(InstallTool, setup_msg)?);
    if !unchanged_dir(&path, dir_id) {
        return InstallTool
            .fail("tool directory changed during installation. Check tools_dir and retry.");
    }
    fs::publish_file(&workspace.path.join("prefix"), &dir.entry("current"))
        .and_then(|()| dir.sync())
        .map(|()| true)
        .io_err(
            InstallTool,
            "cannot publish Pi current. Check tools_dir and preserve any existing current entry",
        )
}
