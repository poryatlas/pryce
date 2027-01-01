use crate::{Result, assets::Selection, fs};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub type Index = BTreeMap<String, Registration>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub root: PathBuf,
    pub overlay: Overlay,
    pub receipt: Option<fs::Identity>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Overlay {
    pub generation: Option<String>,
    pub selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    #[serde(default, skip_serializing_if = "Selection::is_empty")]
    pub assets: Selection,
}

pub fn id(root: &Path) -> String {
    let hash = root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        });
    format!("{hash:016x}")
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn canonical(path: &Path, allow_missing: bool) -> Result<PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(root) if root.is_dir() && root.to_str().is_some() => Ok(root),
        Ok(_) => Err("use a project directory with a UTF-8 path".into()),
        Err(e) if allow_missing && e.kind() == ErrorKind::NotFound && fs::absolute(path) => {
            Ok(path.to_owned())
        }
        Err(e) => Err(fs::error("cannot resolve project directory", e)),
    }
}

pub fn path(data: &Path, id: &str, profile: &str) -> PathBuf {
    data.join("compiled/projects")
        .join(id)
        .join(profile)
        .join("overlay.json")
}

pub fn nearest<'a>(index: &'a Index, cwd: &Path) -> Option<(&'a str, &'a Registration)> {
    index
        .iter()
        .filter(|(_, project)| cwd.starts_with(&project.root))
        .max_by_key(|(_, project)| project.root.components().count())
        .map(|(id, project)| (id.as_str(), project))
}
