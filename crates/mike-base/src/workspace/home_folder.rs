use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::store::persistence::project_state::{home_takes_folder, is_transient_folder};
use crate::store::persistence::{PersistError, PersistHandle};

const WORKSPACE_MARKERS: [&str; 3] = ["CLAUDE.md", "AGENTS.md", ".claude"];

pub fn is_transient(cwd: &Path) -> bool {
    is_transient_folder(&cwd.to_string_lossy())
}

pub fn workspace_folder(cwd: &Path, home: &Path, claude_home: &Path) -> Option<PathBuf> {
    if is_transient(cwd) {
        return None;
    }
    cwd.ancestors()
        .take_while(|dir| *dir != home && dir.starts_with(home))
        .filter(|dir| *dir != claude_home)
        .find(|dir| {
            WORKSPACE_MARKERS
                .iter()
                .any(|marker| dir.join(marker).exists())
        })
        .map(Path::to_path_buf)
}

pub fn top_folder(cwd: &Path, home: &Path) -> Option<PathBuf> {
    let first = cwd.strip_prefix(home).ok()?.components().next()?;
    Some(home.join(first))
}

pub fn host_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute() && home != Path::new("/"))
}

pub fn claude_home(home: &Path) -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

pub fn holds_claude_home(checkout: &Path, claude_home: &Path) -> bool {
    let (checkout, followed) = (real(checkout), real(claude_home));
    let own_folder = checkout.join(".claude");
    let named = claude_home
        .parent()
        .zip(claude_home.file_name())
        .map(|(folder, name)| real(folder).join(name));
    checkout == followed || own_folder == followed || named.is_some_and(|own| own_folder == own)
}

pub fn boundary(checkout: &Path) -> Option<&Path> {
    let own = host_home().is_some_and(|home| holds_claude_home(checkout, &claude_home(&home)));
    (!own).then_some(checkout)
}

pub async fn machine_home_location(
    persist: &PersistHandle,
    machine: Uuid,
    cwd: &str,
) -> Result<Option<Uuid>, PersistError> {
    let Some(home) = host_home() else {
        return Ok(None);
    };
    if !home_takes_folder(cwd) {
        return Ok(None);
    }
    let cwd = Path::new(cwd);
    if !cwd.starts_with(&home) {
        return Ok(None);
    }
    if let Some(top) = top_folder(cwd, &home)
        && persist
            .folder_holds_projects(machine, &top.to_string_lossy())
            .await?
    {
        return Ok(None);
    }
    let root = workspace_folder(cwd, &home, &claude_home(&home)).unwrap_or(home);
    persist
        .ensure_home_location(machine, &root.to_string_lossy())
        .await
}

#[cfg(test)]
#[path = "home_folder_tests.rs"]
mod tests;
