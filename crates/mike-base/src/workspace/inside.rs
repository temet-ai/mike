use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

use rustix::fs::{Mode, OFlags};

use super::placed_link;
use crate::owner_only_file::anchored::open_at;

pub const TEXT_LIMIT: u64 = 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("{} leads outside {}", .path.display(), .root.display())]
    Outside { path: PathBuf, root: PathBuf },
    #[error("{} is a link; nothing is written through it", .0.display())]
    Link(PathBuf),
    #[error("{} is not a regular file", .0.display())]
    NotAFile(PathBuf),
    #[error("{} is larger than {limit} bytes", .path.display())]
    TooLarge { path: PathBuf, limit: u64 },
    #[error("{}: {source}", .path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl PathError {
    pub fn is_missing(&self) -> bool {
        matches!(
            self,
            Self::Io { source, .. }
                if matches!(source.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
        )
    }
}

fn io_at(path: &Path) -> impl FnOnce(std::io::Error) -> PathError + '_ {
    move |source| PathError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn canonical(path: &Path) -> Result<PathBuf, PathError> {
    std::fs::canonicalize(path).map_err(io_at(path))
}

fn contained(base: &Path, path: &Path, resolved: PathBuf) -> Result<PathBuf, PathError> {
    if resolved.starts_with(base) {
        Ok(resolved)
    } else {
        Err(PathError::Outside {
            path: path.to_path_buf(),
            root: base.to_path_buf(),
        })
    }
}

pub fn resolve(root: &Path, path: &Path) -> Result<PathBuf, PathError> {
    resolve_in(&canonical(root)?, path)
}

fn resolve_in(base: &Path, path: &Path) -> Result<PathBuf, PathError> {
    let resolved = canonical(&base.join(path))?;
    contained(base, path, resolved)
}

fn descend(base: &Path, resolved: &Path, flags: OFlags, mode: Mode) -> std::io::Result<File> {
    let relative = resolved
        .strip_prefix(base)
        .map_err(|_| std::io::Error::from(ErrorKind::NotFound))?;
    let mut opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(base)?;
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            return Err(std::io::Error::from(ErrorKind::NotFound));
        };
        opened = if parts.peek().is_some() {
            open_at(
                &opened,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY,
                Mode::empty(),
            )?
        } else {
            open_at(&opened, name, flags | OFlags::NOCTTY, mode)?
        };
    }
    Ok(opened)
}

fn regular(file: File, path: &Path) -> Result<File, PathError> {
    let metadata = file.metadata().map_err(io_at(path))?;
    if metadata.is_file() {
        Ok(file)
    } else {
        Err(PathError::NotAFile(path.to_path_buf()))
    }
}

pub fn open(root: &Path, path: &Path) -> Result<File, PathError> {
    let base = canonical(root)?;
    let resolved = resolve_in(&base, path)?;
    let file = descend(&base, &resolved, OFlags::RDONLY, Mode::empty()).map_err(io_at(path))?;
    regular(file, path)
}

pub fn open_regular(path: &Path) -> Result<File, PathError> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)
        .map_err(io_at(path))?;
    regular(file, path)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Held {
    pub folder: PathBuf,
    pub path: PathBuf,
}

pub fn holder(root: &Path, path: &Path) -> Result<Held, PathError> {
    let base = canonical(root)?;
    match resolve_in(&base, path) {
        Ok(resolved) => Ok(Held {
            folder: base,
            path: resolved,
        }),
        Err(refused @ PathError::Outside { .. }) => placed_here(root, &base, path)?.ok_or(refused),
        Err(error) => Err(error),
    }
}

fn below<'a>(root: &Path, base: &Path, wanted: &'a Path) -> Option<&'a Path> {
    let spelled_as_base = || {
        wanted
            .ancestors()
            .find(|folder| canonical(folder).is_ok_and(|real| real == base))
    };
    [root, base]
        .into_iter()
        .find_map(|folder| wanted.strip_prefix(folder).ok())
        .or_else(|| wanted.strip_prefix(spelled_as_base()?).ok())
}

fn placed_here(root: &Path, base: &Path, path: &Path) -> Result<Option<Held>, PathError> {
    let wanted = root.join(path);
    let Some(relative) = below(root, base, &wanted) else {
        return Ok(None);
    };
    let mut at = base.to_path_buf();
    let mut parts = relative.components();
    while let Some(Component::Normal(name)) = parts.next() {
        let named = at.join(name);
        let real = canonical(&named)?;
        if real.starts_with(base) {
            at = real;
            continue;
        }
        let link = placed_link::leaving(base, &named).map_err(io_at(path))?;
        let untracked = link.map(|link| placed_link::is_untracked(&link));
        if !untracked.transpose().map_err(io_at(path))?.unwrap_or(false) {
            return Ok(None);
        }
        let rest = parts.as_path();
        let folder = if real.is_dir() {
            real.as_path()
        } else {
            real.parent().unwrap_or(&real)
        };
        let target = match rest.as_os_str().is_empty() {
            true => real.clone(),
            false => real.join(rest),
        };
        return Ok(Some(Held {
            folder: folder.to_path_buf(),
            path: resolve_in(folder, &target)?,
        }));
    }
    Ok(None)
}

pub fn open_within(boundary: Option<&Path>, path: &Path) -> Result<File, PathError> {
    match boundary {
        Some(folder) => {
            let held = holder(folder, path)?;
            open(&held.folder, &held.path)
        }
        None => open_regular(path),
    }
}

pub fn read_within(boundary: Option<&Path>, path: &Path, limit: u64) -> Result<Vec<u8>, PathError> {
    read_open(&open_within(boundary, path)?, path, limit)
}

pub fn stays_within(boundary: Option<&Path>, path: &Path) -> bool {
    boundary.is_none_or(|folder| holder(folder, path).is_ok())
}

pub fn read_open(file: &File, path: &Path, limit: u64) -> Result<Vec<u8>, PathError> {
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(io_at(path))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(PathError::TooLarge {
            path: path.to_path_buf(),
            limit,
        });
    }
    Ok(bytes)
}

pub fn read(root: &Path, path: &Path, limit: u64) -> Result<Vec<u8>, PathError> {
    read_open(&open(root, path)?, path, limit)
}

pub fn read_regular(path: &Path, limit: u64) -> Result<Vec<u8>, PathError> {
    read_open(&open_regular(path)?, path, limit)
}

pub fn read_text(root: &Path, path: &Path, limit: u64) -> Result<String, PathError> {
    String::from_utf8(read(root, path, limit)?).map_err(|error| PathError::Io {
        path: path.to_path_buf(),
        source: std::io::Error::new(ErrorKind::InvalidData, error),
    })
}

pub async fn load(root: &Path, path: &Path, limit: u64) -> Result<Vec<u8>, PathError> {
    let (root, wanted) = (root.to_path_buf(), path.to_path_buf());
    off_thread(path, move || read(&root, &wanted, limit)).await
}

pub async fn load_within(
    boundary: Option<&Path>,
    path: &Path,
    limit: u64,
) -> Result<Vec<u8>, PathError> {
    let (boundary, wanted) = (boundary.map(Path::to_path_buf), path.to_path_buf());
    off_thread(path, move || {
        read_within(boundary.as_deref(), &wanted, limit)
    })
    .await
}

async fn off_thread(
    path: &Path,
    read: impl FnOnce() -> Result<Vec<u8>, PathError> + Send + 'static,
) -> Result<Vec<u8>, PathError> {
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|error| io_at(path)(std::io::Error::other(error)))?
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_symlink())
}

fn resolved_folder(base: &Path, path: &Path, folder: &Path) -> Result<PathBuf, PathError> {
    let mut missing = Vec::new();
    let mut at = folder;
    loop {
        match std::fs::canonicalize(at) {
            Ok(real) => {
                let real = contained(base, path, real)?;
                return Ok(missing.iter().rev().fold(real, |dir, name| dir.join(name)));
            }
            Err(source) if source.kind() == ErrorKind::NotFound && !is_link(at) => {
                let (Some(name), Some(above)) = (at.file_name(), at.parent()) else {
                    return Err(io_at(path)(source));
                };
                missing.push(name);
                at = above;
            }
            Err(source) => return Err(io_at(path)(source)),
        }
    }
}

pub fn writable(root: &Path, path: &Path) -> Result<PathBuf, PathError> {
    writable_in(&canonical(root)?, path)
}

fn writable_in(base: &Path, path: &Path) -> Result<PathBuf, PathError> {
    let wanted = base.join(path);
    let (Some(folder), Some(name)) = (wanted.parent(), wanted.file_name()) else {
        return Err(PathError::NotAFile(path.to_path_buf()));
    };
    let target = resolved_folder(base, path, folder)?.join(name);
    if is_link(&target) {
        return Err(PathError::Link(path.to_path_buf()));
    }
    Ok(target)
}

fn open_writable(root: &Path, path: &Path, flags: OFlags) -> Result<File, PathError> {
    let base = canonical(root)?;
    let target = writable_in(&base, path)?;
    let mode = Mode::from_raw_mode(0o666);
    let file = descend(&base, &target, flags | OFlags::CREATE, mode).map_err(io_at(path))?;
    regular(file, path)
}

pub fn create(root: &Path, path: &Path) -> Result<File, PathError> {
    let file = open_writable(root, path, OFlags::WRONLY)?;
    file.set_len(0).map_err(io_at(path))?;
    Ok(file)
}

pub fn open_lock(root: &Path, path: &Path) -> Result<File, PathError> {
    open_writable(root, path, OFlags::RDWR | OFlags::APPEND)
}

pub fn overwrite(root: &Path, path: &Path, bytes: &[u8]) -> Result<(), PathError> {
    create(root, path)?.write_all(bytes).map_err(io_at(path))
}

#[cfg(test)]
#[path = "inside_tests.rs"]
mod tests;
