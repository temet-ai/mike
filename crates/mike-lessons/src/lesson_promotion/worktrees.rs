use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::model::STANDING_FILE;

pub(super) fn common_dir(checkout: &Path) -> Option<PathBuf> {
    let git = checkout.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let text = fs::read_to_string(&git).ok()?;
    let pointer = text.trim().strip_prefix("gitdir:")?.trim();
    let gitdir = checkout.join(pointer).canonicalize().ok()?;
    match fs::read_to_string(gitdir.join("commondir")) {
        Ok(recorded) => gitdir.join(recorded.trim()).canonicalize().ok(),
        Err(_) => Some(gitdir),
    }
}

fn canonical_common_dir(checkout: &Path) -> Option<PathBuf> {
    common_dir(checkout)?.canonicalize().ok()
}

fn main_worktree(common: &Path) -> Option<PathBuf> {
    common
        .file_name()
        .is_some_and(|name| name == ".git")
        .then(|| common.parent().map(Path::to_path_buf))
        .flatten()
}

fn recorded_worktree(entry: &Path) -> Option<PathBuf> {
    let recorded = fs::read_to_string(entry.join("gitdir")).ok()?;
    let git_file = entry.join(recorded.trim());
    git_file.parent().map(Path::to_path_buf)
}

pub(super) fn linked_worktrees(checkout: &Path) -> BTreeSet<PathBuf> {
    let (Ok(own), Some(common)) = (checkout.canonicalize(), canonical_common_dir(checkout)) else {
        return BTreeSet::new();
    };
    let recorded = fs::read_dir(common.join("worktrees"))
        .into_iter()
        .flatten()
        .filter_map(|entry| recorded_worktree(&entry.ok()?.path()));
    main_worktree(&common)
        .into_iter()
        .chain(recorded)
        .filter_map(|worktree| worktree.canonicalize().ok())
        .filter(|worktree| *worktree != own)
        .filter(|worktree| canonical_common_dir(worktree).as_ref() == Some(&common))
        .collect()
}

pub(super) struct StandingCopy {
    pub checkout: PathBuf,
    pub body: String,
}

pub(super) fn standing_copies(
    standing: &BTreeMap<PathBuf, String>,
    checkouts: &BTreeMap<PathBuf, PathBuf>,
) -> BTreeMap<PathBuf, StandingCopy> {
    let with_their_own: BTreeSet<PathBuf> = checkouts
        .values()
        .filter_map(|checkout| checkout.canonicalize().ok())
        .collect();
    let mut copies = BTreeMap::new();
    for (path, checkout) in checkouts {
        let Some(body) = standing.get(path) else {
            continue;
        };
        for worktree in linked_worktrees(checkout).difference(&with_their_own) {
            copies
                .entry(worktree.join(STANDING_FILE))
                .or_insert_with(|| StandingCopy {
                    checkout: checkout.clone(),
                    body: body.clone(),
                });
        }
    }
    copies
}

#[cfg(test)]
#[path = "worktrees_tests.rs"]
mod worktrees_tests;
