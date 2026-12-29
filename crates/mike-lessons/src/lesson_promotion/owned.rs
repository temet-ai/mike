use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::model::MARKER;
use super::worktrees::StandingCopy;
use crate::workspace::inside::{self, PathError};

const CLIENT_FOLDERS: [&str; 2] = [".claude", ".codex"];
const MAX_OWNED_BYTES: u64 = 8 * 1024 * 1024;

pub(super) type Manifest = BTreeMap<String, String>;
pub(super) type Conflicts = BTreeMap<String, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) enum Was {
    #[serde(rename = "changed")]
    Changed,
    #[serde(rename = "not recorded")]
    NotRecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) enum Now {
    #[serde(rename = "written again")]
    WrittenAgain,
    #[serde(rename = "removed")]
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Replaced {
    pub old_text: String,
    pub was: Was,
    pub now: Now,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Reconciled {
    pub conflicts: Conflicts,
    pub replaced: BTreeMap<String, Replaced>,
}

impl Reconciled {
    fn note(&mut self, path: &str, outcome: Result<Option<Replaced>, String>) -> bool {
        let settled = outcome.is_ok();
        match outcome {
            Ok(None) => {}
            Ok(Some(replaced)) => {
                self.replaced.insert(path.to_owned(), replaced);
            }
            Err(message) => {
                self.conflicts.insert(path.to_owned(), message);
            }
        }
        settled
    }
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn atomic_write(path: &Path, body: impl AsRef<[u8]>) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".mike-")
        .tempfile_in(parent)?;
    staged.write_all(body.as_ref())?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn left_alone(refusal: &str, path: &Path) -> String {
    format!(
        "{refusal}: {}; it does not hold mike's marker, so mike left it alone; move it away, or add the line `{MARKER}` to hand it to mike",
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

fn is_marked(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(bytes).contains(MARKER)
}

pub(super) fn already_holds(path: &Path, body: &str) -> bool {
    existing_file(path).is_ok_and(|existing| existing == body.as_bytes())
}

pub(super) fn write_owned(
    path: &Path,
    body: &str,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> Result<Option<Replaced>, String> {
    let key = path.display().to_string();
    let mut replaced = None;
    if path.exists() {
        let existing = existing_file(path)?;
        if existing == body.as_bytes() {
            manifest.insert(key, sha256_hex(&existing));
            return Ok(None);
        }
        if !is_marked(&existing) {
            return Err(left_alone(
                "Generated memory/skill was edited or is not owned",
                path,
            ));
        }
        let was = match manifest.get(&key) {
            Some(recorded) if *recorded == sha256_hex(&existing) => None,
            Some(_) => Some(Was::Changed),
            None => Some(Was::NotRecorded),
        };
        if let Some(was) = was {
            replaced = Some(Replaced {
                old_text: archive(&key, &existing, state, apply)?,
                was,
                now: Now::WrittenAgain,
            });
        }
    }
    if apply {
        atomic_write(path, body).map_err(|error| format!("Could not write {key}: {error}"))?;
    }
    manifest.insert(key, sha256_hex(body.as_bytes()));
    Ok(replaced)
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

fn archive(path: &str, bytes: &[u8], state: &Path, apply: bool) -> Result<String, String> {
    let content = sha256_hex(bytes);
    let kept = state.join("retired").join(format!(
        "{}-{}.md",
        sha256_hex(path.as_bytes()),
        &content[..12]
    ));
    if apply {
        atomic_write(&kept, bytes)
            .map_err(|error| format!("Could not keep a copy of {path}: {error}"))?;
    }
    Ok(kept.display().to_string())
}

fn retire(
    old: &str,
    recorded: &str,
    state: &Path,
    apply: bool,
) -> Result<Option<Replaced>, String> {
    let path = Path::new(old);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = existing_file(path)?;
    if !is_marked(&bytes) {
        return Err(left_alone("Preserved manually edited retired file", path));
    }
    let old_text = archive(old, &bytes, state, apply)?;
    if apply {
        fs::remove_file(path).map_err(|error| format!("Could not remove {old}: {error}"))?;
        remove_emptied_directories(path);
    }
    Ok((sha256_hex(&bytes) != recorded).then_some(Replaced {
        old_text,
        was: Was::Changed,
        now: Now::Removed,
    }))
}

pub(super) fn reconcile(
    desired: &BTreeMap<String, String>,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> Reconciled {
    let mut reconciled = Reconciled::default();
    for (path, body) in desired {
        if !led_away(Path::new(path), state) {
            let outcome = write_owned(Path::new(path), body, manifest, state, apply);
            reconciled.note(path, outcome);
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
        let outcome = retire(&old, &recorded, state, apply);
        if reconciled.note(&old, outcome) {
            manifest.remove(&old);
        }
    }
    reconciled
}

pub(super) fn reconcile_with_copies(
    desired: &BTreeMap<String, String>,
    copies: &BTreeMap<PathBuf, StandingCopy>,
    manifest: &mut Manifest,
    state: &Path,
    apply: bool,
) -> Reconciled {
    let mut copied: Manifest = copies
        .keys()
        .filter_map(|path| manifest.remove_entry(&path.display().to_string()))
        .collect();
    let mut reconciled = reconcile(desired, manifest, state, apply);
    for (path, copy) in copies {
        if !led_away(path, state) {
            let outcome = write_owned(path, &copy.body, &mut copied, state, apply);
            reconciled.note(&path.display().to_string(), outcome);
        }
    }
    manifest.append(&mut copied);
    reconciled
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

#[cfg(test)]
#[path = "replaced_tests.rs"]
mod replaced_tests;
