use serde::{Deserialize, Serialize};
use std::{
    ffi::{CString, OsStr, c_char, c_int},
    fs::{self, DirBuilder, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, symlink},
        },
    },
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const NONBLOCK: i32 = 0o4000;
pub const FILE_LIMIT: u64 = 256 * 1024;

unsafe extern "C" {
    fn renameat2(
        old_dir: c_int,
        old: *const c_char,
        new_dir: c_int,
        new: *const c_char,
        flags: u32,
    ) -> c_int;
    fn access(path: *const c_char, mode: c_int) -> c_int;
}

pub fn error(label: &str, cause: io::Error) -> String {
    format!("{label}: {cause}")
}

pub fn fnv64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}

pub fn optional<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn normalize(path: &Path) -> io::Result<PathBuf> {
    let mut output = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // Collapsing a symlink followed by '..' can select a different directory.
                if !fs::symlink_metadata(&output)?.is_dir() {
                    return Err(io::Error::other("'..' follows a symlink or non-directory"));
                }
                fs::metadata(output.join(".."))?;
                output.pop();
            }
            _ => output.push(part),
        }
    }
    Ok(output)
}

pub fn absolute(path: &Path) -> bool {
    let bytes = path.as_os_str().as_bytes();
    bytes == b"/"
        || (path.is_absolute()
            && bytes[1..]
                .split(|&byte| byte == b'/')
                .all(|part| !matches!(part, b"" | b"." | b"..")))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    device: u64,
    inode: u64,
}

impl Identity {
    pub const MAX: Self = Self {
        device: u64::MAX,
        inode: u64::MAX,
    };
}

impl From<&Metadata> for Identity {
    fn from(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        }
    }
}

fn changed() -> io::Error {
    io::Error::other("path changed or has an unexpected file type")
}

fn open_checked(path: &Path, expected: &Metadata) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(NONBLOCK)
        .open(path)?;
    let id = Identity::from(expected);
    if Identity::from(&file.metadata()?) != id || Identity::from(&fs::symlink_metadata(path)?) != id
    {
        return Err(changed());
    }
    Ok(file)
}

// Walk one directory at a time, anchoring each lookup to its open parent.
pub struct Dir(File);

impl Dir {
    pub fn open(path: &Path, create: bool) -> io::Result<Option<Self>> {
        let mut dir = Self(File::open("/")?);
        for part in path.components() {
            let name = match part {
                Component::RootDir => continue,
                Component::Normal(name) => name,
                _ => return Err(changed()),
            };
            let next = dir.entry(name);
            let mut metadata = optional(fs::symlink_metadata(&next))?;
            if metadata.is_none() && create {
                match mkdir(&next) {
                    Ok(()) => dir.sync()?,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
                metadata = Some(fs::symlink_metadata(&next)?);
            }
            let Some(metadata) = metadata else {
                return Ok(None);
            };
            if !metadata.is_dir() {
                return Err(io::Error::other(
                    "directory path contains a symlink or non-directory",
                ));
            }
            dir = Self(open_checked(&next, &metadata)?);
        }
        Ok(Some(dir))
    }

    pub fn entry(&self, name: impl AsRef<OsStr>) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", self.0.as_raw_fd())).join(name.as_ref())
    }

    pub fn sync(&self) -> io::Result<()> {
        self.0.sync_all()
    }

    pub fn remove_file(&self, path: &Path) -> io::Result<()> {
        fs::remove_file(path).and_then(|()| self.sync())
    }

    pub fn lock(&self, exclusive: bool) -> io::Result<()> {
        if exclusive {
            self.0.lock()
        } else {
            self.0.lock_shared()
        }
    }
}

pub fn mkdir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}

pub enum RegularFile {
    Missing,
    TooLarge,
    Opened(File),
}

pub fn open_regular_bounded(path: &Path) -> io::Result<RegularFile> {
    let Some(metadata) = optional(fs::symlink_metadata(path))? else {
        return Ok(RegularFile::Missing);
    };
    if !metadata.is_file() {
        return Err(changed());
    }
    if metadata.len() > FILE_LIMIT {
        return Ok(RegularFile::TooLarge);
    }
    open_checked(path, &metadata).map(RegularFile::Opened)
}

pub fn open_regular(path: &Path) -> io::Result<Option<File>> {
    match open_regular_bounded(path)? {
        RegularFile::Missing => Ok(None),
        RegularFile::TooLarge => Err(changed()),
        RegularFile::Opened(file) => Ok(Some(file)),
    }
}

pub fn file_identity(path: &Path) -> io::Result<Option<Identity>> {
    optional(fs::symlink_metadata(path))?
        .map(|metadata| {
            metadata
                .is_file()
                .then(|| Identity::from(&metadata))
                .ok_or_else(changed)
        })
        .transpose()
}

pub enum Verified {
    Absent,
    Valid(Vec<u8>),
    Changed,
}

pub fn read_verified(path: &Path, id: Identity, checksum: u64) -> io::Result<Verified> {
    match file_identity(path)? {
        None => return Ok(Verified::Absent),
        Some(found) if found != id => return Ok(Verified::Changed),
        Some(_) => {}
    }
    let Some(bytes) = read(path)?.filter(|bytes| fnv64(bytes) == checksum) else {
        return Ok(Verified::Changed);
    };
    Ok(if file_identity(path)? == Some(id) {
        Verified::Valid(bytes)
    } else {
        Verified::Changed
    })
}

pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    open_regular(path)?.map(read_bounded).transpose()
}

fn read_bounded(file: File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(FILE_LIMIT + 1).read_to_end(&mut bytes)?;
    (bytes.len() as u64 <= FILE_LIMIT)
        .then_some(bytes)
        .ok_or_else(changed)
}

pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_file(path, bytes).map(|_| ())
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<Identity> {
    if bytes.len() as u64 > FILE_LIMIT {
        return Err(io::Error::other("managed file exceeds the size limit"));
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let id = Identity::from(&file.metadata()?);
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        if fs::symlink_metadata(path).is_ok_and(|metadata| Identity::from(&metadata) == id) {
            let _ = fs::remove_file(path);
        }
        return Err(e);
    }
    Ok(id)
}

pub fn token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}-{nanos}", std::process::id())
}

pub fn valid_token(value: &str) -> bool {
    value.split_once('-').is_some_and(|(pid, time)| {
        pid.parse::<u32>().is_ok()
            && time.parse::<u128>().is_ok()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
    })
}

fn cpath(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| changed())
}

pub fn executable(path: &Path) -> bool {
    const X_OK: c_int = 1;
    cpath(path).is_ok_and(|path| unsafe { access(path.as_ptr(), X_OK) == 0 })
}

pub fn publish_file(from: &Path, to: &Path) -> io::Result<()> {
    rename(from, to, 1)
}

pub fn exchange(from: &Path, to: &Path) -> io::Result<()> {
    rename(from, to, 2)
}

fn rename(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    const AT_FDCWD: c_int = -100;
    let (from, to) = (cpath(from)?, cpath(to)?);
    // Both CStrings stay alive across the syscall.
    if unsafe { renameat2(AT_FDCWD, from.as_ptr(), AT_FDCWD, to.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn write_atomic(dir: &Dir, name: &str, bytes: &[u8], new: bool) -> io::Result<()> {
    let temp = dir.entry(format!(".owner-{}.tmp", token()));
    write_new(&temp, bytes)?;
    let target = dir.entry(name);
    let result = if new {
        publish_file(&temp, &target)
    } else {
        fs::rename(&temp, &target)
    };
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.and_then(|()| dir.sync())
}

pub enum Contents<'a> {
    File(&'a [u8]),
    Link(&'a Path),
    Directory,
}

impl Contents<'_> {
    pub fn create(&self, path: &Path) -> io::Result<Identity> {
        match self {
            Self::File(bytes) => return write_file(path, bytes),
            Self::Link(target) => symlink(target, path)?,
            Self::Directory => mkdir(path)?,
        }
        Ok(Identity::from(&fs::symlink_metadata(path)?))
    }

    pub fn matches(&self, path: &Path, metadata: &Metadata) -> io::Result<bool> {
        match self {
            Self::File(bytes) if metadata.is_file() => Ok(metadata.len() == bytes.len() as u64
                && read_bounded(open_checked(path, metadata)?)? == *bytes
                && Identity::from(&fs::symlink_metadata(path)?) == Identity::from(metadata)),
            Self::Link(target) if metadata.is_symlink() => Ok(fs::read_link(path)? == *target),
            Self::Directory => Ok(metadata.is_dir()),
            _ => Ok(false),
        }
    }
}
