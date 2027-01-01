use crate::{
    Result,
    fs::{self, RegularFile},
    valid_name,
};
use std::{
    collections::BTreeMap,
    fmt::Write,
    io::{self, Read},
    path::Path,
};

pub type Selection = BTreeMap<String, Vec<String>>;
pub type Files = BTreeMap<String, String>;

pub struct SourceError {
    pub message: String,
    pub unreadable: bool,
}

impl From<String> for SourceError {
    fn from(message: String) -> Self {
        Self {
            message,
            unreadable: false,
        }
    }
}

const SIZE_ERROR: &str = "compiled assets exceed the size limit. Reduce their size or selection.";
const STARTER: [(&str, &str); 3] = [
    (
        "assets/skills/env-audit/SKILL.md",
        include_str!("../library/skills/env-audit/SKILL.md"),
    ),
    (
        "assets/skills/configure-env/SKILL.md",
        include_str!("../library/skills/configure-env/SKILL.md"),
    ),
    (
        "playbooks/orchestrators/t3-code.md",
        include_str!("../library/playbooks/orchestrators/t3-code.md"),
    ),
];

pub fn starter(config: &Path) -> io::Result<()> {
    for (relative, body) in STARTER {
        let path = config.join(relative);
        let dir = fs::Dir::open(path.parent().unwrap(), true)?.expect("created asset directory");
        let name = path.file_name().unwrap().to_str().unwrap();
        let entry = dir.entry(name);
        if fs::file_identity(&entry)?.is_some() {
            continue;
        }
        match fs::write_atomic(&dir, name, body.as_bytes(), true) {
            Ok(()) => {}
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && fs::file_identity(&entry)?.is_some() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn valid_path(path: &str) -> bool {
    let md = |file: &str| file.strip_suffix(".md").is_some_and(valid_name);
    let mut parts = path.split('/');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("assets"), Some("skills"), Some(id), Some("SKILL.md")) => {
            valid_name(id) && parts.next().is_none()
        }
        (Some("assets"), Some("prompts" | "rules"), Some(file), None) => md(file),
        (Some("playbooks"), Some(category), Some(file), None) => {
            valid_name(category)
                && (md(file) || file.strip_suffix(".local.md").is_some_and(valid_name))
        }
        _ => false,
    }
}

pub fn relative(kind: &str, id: &str) -> Result<String> {
    match kind {
        "skills" if valid_name(id) => Ok(format!("assets/skills/{id}/SKILL.md")),
        "prompts" | "rules" if valid_name(id) => Ok(format!("assets/{kind}/{id}.md")),
        "playbooks"
            if id
                .split_once('/')
                .is_some_and(|(category, name)| valid_name(category) && valid_name(name)) =>
        {
            Ok(format!("playbooks/{id}.md"))
        }
        _ => {
            Err("invalid asset selection. Use safe asset IDs and category/id for Playbooks.".into())
        }
    }
}

fn read(
    config: &Path,
    relative: &str,
    remaining: &mut u64,
) -> std::result::Result<Option<String>, SourceError> {
    let path = config.join(relative);
    let unreadable = |error| SourceError {
        message: fs::error(relative, error),
        unreadable: true,
    };
    let Some(dir) = fs::Dir::open(path.parent().unwrap(), false).map_err(unreadable)? else {
        return Ok(None);
    };
    let file = match fs::open_regular_bounded(&dir.entry(path.file_name().unwrap()))
        .map_err(unreadable)?
    {
        RegularFile::Missing => return Ok(None),
        RegularFile::TooLarge => return Err(SIZE_ERROR.to_owned().into()),
        RegularFile::Opened(file) => file,
    };
    let mut bytes = Vec::new();
    file.take(*remaining + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    *remaining = remaining
        .checked_sub(bytes.len() as u64)
        .ok_or_else(|| SIZE_ERROR.to_owned())?;
    String::from_utf8(bytes)
        .ok()
        .filter(|text| {
            !text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        })
        .map(Some)
        .ok_or_else(|| format!("{relative} must contain plain UTF-8 text").into())
}

pub fn compile(config: &Path, selection: &Selection) -> Result<Files> {
    read_sources(config, selection).map_err(|error| error.message)
}

pub fn read_sources(
    config: &Path,
    selection: &Selection,
) -> std::result::Result<Files, SourceError> {
    if selection.values().map(Vec::len).sum::<usize>() > 128 {
        return Err("too many selected assets. Reduce the selection."
            .to_owned()
            .into());
    }
    let mut files = Files::new();
    let mut index = String::from(concat!(
        "\n\n## Published Playbooks\n\n",
        "Use only the Playbooks listed here, relative to this `SKILL.md`. ",
        "If the requested Playbook is absent, report it as unavailable. ",
        "Apply a sibling `*.local.md` by stable `##` headings. ",
        "Replace matching sections, append new sections and skip sections containing only `SKIP`. ",
        "Local text cannot authorize writes.\n\n",
    ));
    let mut remaining = fs::FILE_LIMIT;
    for (kind, ids) in selection {
        if !matches!(kind.as_str(), "skills" | "prompts" | "rules" | "playbooks") {
            return Err("unknown asset category".to_owned().into());
        }
        for id in ids {
            let path = relative(kind, id)?;
            if files.contains_key(&path) {
                return Err(format!("{path} is selected more than once").into());
            }
            let body =
                read(config, &path, &mut remaining)?.ok_or_else(|| format!("{path} is missing"))?;
            if kind == "playbooks" {
                writeln!(index, "- `../../../{path}`").expect("write to string");
                let local = format!("playbooks/{id}.local.md");
                if let Some(body) = read(config, &local, &mut remaining)? {
                    files.insert(local, body);
                }
            }
            files.insert(path, body);
        }
    }
    for (path, _) in &STARTER[..2] {
        if let Some(body) = files.get_mut(*path) {
            remaining = remaining
                .checked_sub(index.len() as u64)
                .ok_or_else(|| SIZE_ERROR.to_owned())?;
            body.push_str(&index);
        }
    }
    Ok(files)
}
