use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::git_repo::{is_checkout_root, off_request_threads, repo_identity};
use super::home_folder::{host_home, is_transient};

const REPOSITORIES_NEEDED: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryFolder {
    pub root: PathBuf,
    pub origins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownFolder {
    pub project_id: i64,
    pub origins: Vec<String>,
}

pub async fn repository_folder_bounded(cwd: &Path) -> Option<RepositoryFolder> {
    let cwd = cwd.to_path_buf();
    off_request_threads("folder of repositories", move || {
        repository_folder(&cwd, host_home().as_deref())
    })
    .await
    .flatten()
}

pub fn repository_folder(cwd: &Path, home: Option<&Path>) -> Option<RepositoryFolder> {
    if !cwd.is_absolute() || is_transient(cwd) || !cwd.is_dir() {
        return None;
    }
    if cwd.ancestors().any(is_checkout_root) {
        return None;
    }
    cwd.ancestors()
        .take_while(|dir| dir.parent().is_some() && !is_home(dir, home))
        .filter(|dir| !is_transient(dir))
        .find_map(holding_repositories)
}

fn is_home(dir: &Path, home: Option<&Path>) -> bool {
    let of_a_user = dir
        .parent()
        .is_some_and(|above| above == Path::new("/home") || above == Path::new("/Users"));
    of_a_user || dir == Path::new("/root") || home == Some(dir)
}

fn holding_repositories(dir: &Path) -> Option<RepositoryFolder> {
    let mut origins = BTreeSet::new();
    let mut without_origin = BTreeSet::new();
    let children = std::fs::read_dir(dir).ok()?.filter_map(Result::ok);
    let folders = children.filter(|child| child.file_type().is_ok_and(|kind| kind.is_dir()));
    let checkouts = folders
        .map(|folder| folder.path())
        .filter(|path| is_checkout_root(path));
    for repository in checkouts.filter_map(|path| repo_identity(&path)) {
        match repository.origin_url {
            Some(origin) => origins.insert(origin),
            None => without_origin.insert(
                std::fs::canonicalize(&repository.main_root).unwrap_or(repository.main_root),
            ),
        };
    }
    (origins.len() + without_origin.len() >= REPOSITORIES_NEEDED).then(|| RepositoryFolder {
        root: dir.to_path_buf(),
        origins: origins.into_iter().collect(),
    })
}

pub fn project_of_same_folder(origins: &[String], known: &[KnownFolder]) -> Option<i64> {
    let here: BTreeSet<&String> = origins.iter().collect();
    known
        .iter()
        .filter_map(|folder| {
            let there: BTreeSet<&String> = folder.origins.iter().collect();
            let shared = here.intersection(&there).count();
            let all = here.union(&there).count();
            (shared >= REPOSITORIES_NEEDED && shared * 2 >= all).then(|| {
                let in_thousandths = shared * 1000 / all;
                (in_thousandths, Reverse(folder.project_id))
            })
        })
        .max()
        .map(|(_, Reverse(project_id))| project_id)
}

#[cfg(test)]
#[path = "git_repo_folder_tests.rs"]
mod tests;
