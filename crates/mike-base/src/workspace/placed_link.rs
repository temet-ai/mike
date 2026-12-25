use std::ffi::OsString;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_HOPS: usize = 40;
const NO_CHECKOUT: [&str; 2] = ["not a git repository", "cannot use bare repository"];

pub(super) fn leaving(base: &Path, link: &Path) -> Result<Option<PathBuf>> {
    let mut link = link.to_path_buf();
    for _ in 0..MAX_HOPS {
        let Some(folder) = link.parent() else {
            return Ok(None);
        };
        let target = folder.join(std::fs::read_link(&link)?);
        let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
            return Ok(Some(link));
        };
        let next = folder.canonicalize()?.join(name);
        if !next.starts_with(base) || !next.is_symlink() {
            return Ok(Some(link));
        }
        link = next;
    }
    Ok(None)
}

pub(super) fn is_untracked(link: &Path) -> Result<bool> {
    let (Some(folder), Some(name)) = (link.parent(), link.file_name()) else {
        return Ok(false);
    };
    let mut wanted = OsString::from(":(literal)");
    wanted.push(name);
    let output = Command::new("git")
        .args(["-c", "safe.bareRepository=explicit"])
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(folder)
        .args(["ls-files", "--others", "--error-unmatch", "--"])
        .arg(wanted)
        .env("LC_ALL", "C")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .output()
        .map_err(Error::other)?;
    match output.status.code() {
        Some(0) => Ok(!output.stdout.is_empty()),
        Some(1) => Ok(false),
        _ => {
            let why = String::from_utf8_lossy(&output.stderr);
            if NO_CHECKOUT.iter().any(|known| why.contains(known)) {
                Ok(false)
            } else {
                Err(Error::other(format!("git could not say: {}", why.trim())))
            }
        }
    }
}
