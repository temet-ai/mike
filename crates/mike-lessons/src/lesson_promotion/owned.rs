use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::model::MARKER;
use super::worktrees::StandingCopy;
use crate::workspace::inside::{self, PathError};

const CLIENT_FOLDERS: [&str; 2] = [".claude", ".codex"];
const MAX_OWNED_BYTES: u64 = 8 * 1024 * 1024;

pub(super) type Manifest = BTreeMap<String, String>;
pub(super) type Conflicts = BTreeMap<String, String>;

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn atomic_write(path: &Path, body: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".mike-")
        .tempfile_in(parent)?;
    staged.write_all(body.as_bytes())?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn conflict_message(path: &Path) -> String {
    format!(
        "Generated memory/skill was edited or is not owned: {}; preserve and reconcile it",
        path.display()
    )
}

fn checkout_of(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|folder| {
            folder
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| CLIENT_FOLDERS.contains(&name))
        })
        .and_then(Path::parent)
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn is_the_operators_own(checkout: &Path, state: &Path) -> bool {
    state.starts_with(checkout) || real(state).starts_with(real(checkout))
}

pub(super) fn leads_outside(checkout: &Path, path: &Path, state: &Path) -> bool {
    if is_the_operators_own(checkout, state) {
        return false;
    }
    match inside::writable(checkout, path) {
        Err(PathError::Outside { .. }) => true,
        Err(PathError::Link(_)) => inside::resolve(checkout, path).is_err(),
        Err(error) => error.is_missing() && checkout.exists(),
        Ok(_) => false,
    }
}

fn led_away(path: &Path, state: &Path) -> bool {
    let away = checkout_of(path).is_some_and(|checkout| leads_outside(checkout, path, state));
    if away {
        tracing::info!(path = %path.display(),
            "lesson promotion: the path leads outside its checkout, so the file is neither read, written nor deleted");
    }
    away
}

fn existing_file(path: &Path) -> Result<Vec<u8>, String> {
    inside::read_regular(path, MAX_OWNED_BYTES).map_err(|error| format!("Left alone: {error}"))
}

pub(super) enum Owned {
    Written,
    Adopted,
    Conflict(String),
}

pub(super) fn write_owned(
    path: &Path,
    body: &str,
    manifest: &mut Manifest,
    apply: bool,
) -> std::io::Result<Owned> {
    let key = path.display().to_string();
    let digest = sha256_hex(body.as_bytes());
    if path.exists() {
        let existing = match existing_file(path) {
            Ok(existing) => existing,
            Err(refused) => return Ok(Owned::Conflict(refused)),
        };
        let owned = manifest
            .get(&key)
            .is_some_and(|known| *known == sha256_hex(&existing));
        if existing == body.as_bytes() {
            manifest.insert(key, digest);
            return Ok(if owned {
                Owned::Written
            } else {
                Owned::Adopted
            });
        }
        if !owned {
            return Ok(Owned::Conflict(conflict_message(path)));
        }
    }
    if apply {
        atomic_write(path, body)?;
    }
    manifest.insert(key, digest);
    Ok(Owned::Written)
}

fn remove_emptied_directories(path: &Path) {
    for directory in [path.parent(), path.parent().and_then(Path::parent)]
        .into_iter()
        .flatten()
    {
        if fs::remove_dir(directory).is_err() {
            break;
        }
    }
}

fn archive(path: &str, bytes: &[u8], state: &Path) -> std::io::Result<()> {
    let kept = state
        .join("retired")
        .join(format!("{}.md", sha256_hex(path.as_bytes())));
    atomic_write(&kept, &String::from_utf8_lossy(bytes))
}

fn retire(old: &str, recorded: &str, state: &Path, apply: bool) -> std::io::Result<Option<String>> {
    let path = Path::new(old);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = match existing_file(path) {
        Ok(bytes) => bytes,
        Err(refused) => return Ok(Some(refused)),
    };
    if sha256_hex(&bytes) != recorded {
        return Ok(Some(format!(
            "Preserved manually edited retired file: {}",
            path.display()
        )));
    }
    if apply {
        archive(old, &bytes, state)?;
        fs::remove_file(path)?;
        remove_emptied_directories(path);
    }
    Ok(None)
}

pub(super) fn reconcile(
    desired: &BTreeMap<String, String>,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> Conflicts {
    let mut conflicts = Conflicts::new();
    for (path, body) in desired {
        if led_away(Path::new(path), state) {
            continue;
        }
        let taken_back = take_back(Path::new(path), body, manifest, state, apply)
            .map_err(|error| format!("Could not keep a copy of {path}: {error}"));
        let left = match taken_back {
            Ok(()) => write_or_report(Path::new(path), body, manifest, apply),
            Err(message) => Some(message),
        };
        if let Some(message) = left {
            conflicts.insert(path.clone(), message);
        }
    }
    let retired: Vec<(String, String)> = manifest
        .iter()
        .filter(|(old, _)| !desired.contains_key(*old))
        .map(|(old, recorded)| (old.clone(), recorded.clone()))
        .collect();
    for (old, recorded) in retired {
        if led_away(Path::new(&old), state) {
            continue;
        }
        let left = retire(&old, &recorded, state, apply)
            .unwrap_or_else(|error| Some(format!("Could not remove {old}: {error}")));
        match left {
            Some(message) => {
                conflicts.insert(old, message);
            }
            None => {
                manifest.remove(&old);
            }
        }
    }
    conflicts
}

fn unrecorded_generated(path: &Path, manifest: &Manifest) -> Option<Vec<u8>> {
    if manifest.contains_key(&path.display().to_string()) || !path.exists() {
        return None;
    }
    existing_file(path)
        .ok()
        .filter(|existing| String::from_utf8_lossy(existing).contains(MARKER))
}

fn adopt_generated(path: &Path, manifest: &mut Manifest) {
    if let Some(existing) = unrecorded_generated(path, manifest) {
        manifest.insert(path.display().to_string(), sha256_hex(&existing));
    }
}

fn take_back(
    path: &Path,
    body: &str,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> std::io::Result<()> {
    let Some(existing) = unrecorded_generated(path, manifest) else {
        return Ok(());
    };
    let key = path.display().to_string();
    if apply && existing != body.as_bytes() {
        archive(&key, &existing, state)?;
    }
    manifest.insert(key, sha256_hex(&existing));
    Ok(())
}

fn write_or_report(
    path: &Path,
    body: &str,
    manifest: &mut Manifest,
    apply: bool,
) -> Option<String> {
    match write_owned(path, body, manifest, apply) {
        Ok(Owned::Written | Owned::Adopted) => None,
        Ok(Owned::Conflict(message)) => Some(message),
        Err(error) => Some(format!("Could not write {}: {error}", path.display())),
    }
}

pub(super) fn reconcile_with_copies(
    desired: &BTreeMap<String, String>,
    copies: &BTreeMap<PathBuf, StandingCopy>,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> Conflicts {
    let mut copied: Manifest = copies
        .keys()
        .filter_map(|path| manifest.remove_entry(&path.display().to_string()))
        .collect();
    let mut conflicts = reconcile(desired, manifest, state, apply);
    for (path, copy) in copies {
        if led_away(path, state) {
            continue;
        }
        adopt_generated(path, &mut copied);
        if let Some(message) = write_or_report(path, &copy.body, &mut copied, apply) {
            conflicts.insert(path.display().to_string(), message);
        }
    }
    manifest.append(&mut copied);
    conflicts
}

const EXCLUDE: &str = "info/exclude";

pub(super) fn add_exclude_lines(common: &Path, lines: &[String]) -> std::io::Result<()> {
    let exclude = Path::new(EXCLUDE);
    let target = inside::writable(common, exclude).map_err(std::io::Error::other)?;
    let mut text = match inside::read(common, exclude, MAX_OWNED_BYTES) {
        Ok(bytes) => String::from_utf8(bytes).map_err(std::io::Error::other)?,
        Err(error) if error.is_missing() => String::new(),
        Err(error) => return Err(std::io::Error::other(error)),
    };
    let have: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut missing: Vec<&String> = Vec::new();
    for line in lines {
        if !have.contains(line) && !missing.contains(&line) {
            missing.push(line);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in missing {
        text.push_str(line);
        text.push('\n');
    }
    atomic_write(&target, &text)
}

#[cfg(test)]
#[path = "owned_tests.rs"]
mod owned_tests;
