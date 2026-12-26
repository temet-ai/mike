use crate::store::persistence::fleet_repo::FleetPersist as _;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::author::{Authorship, Window, from_shell_runs};
use super::git::Git;
use super::git_calls::{Dir, git_calls};
use super::record::Marked;
use crate::change_record::ShellRun;
use crate::change_record::placed::Placed;
use crate::store::persistence::{PersistError, PersistHandle};

const MOVES_HEAD: &[&str] = &[
    "commit",
    "rebase",
    "cherry-pick",
    "merge",
    "pull",
    "am",
    "revert",
    "reset",
    "switch",
    "checkout",
];
const MOVES_NAMED_BRANCH: &[&str] = &["branch", "update-ref", "fetch", "worktree", "rebase"];
const MOVES_REMOTE: &[&str] = &["push", "fetch", "pull", "remote"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    Branch(String),
    Remote { tip: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
}

pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut all = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in porcelain.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            all.extend(current.take());
            current = Some(Worktree {
                path: path.to_owned(),
                ..Worktree::default()
            });
        } else if let Some(tree) = current.as_mut() {
            if let Some(head) = line.strip_prefix("HEAD ") {
                tree.head = Some(head.to_owned());
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                tree.branch = Some(branch.to_owned());
            }
        }
    }
    all.extend(current);
    all
}

pub fn home<'a>(moved: &Moved, worktrees: &'a [Worktree]) -> Option<&'a str> {
    let holding: Vec<&str> = worktrees
        .iter()
        .filter(|tree| match moved {
            Moved::Branch(branch) => tree.branch.as_ref() == Some(branch),
            Moved::Remote { tip } => tree.head.as_ref() == Some(tip),
        })
        .map(|tree| tree.path.as_str())
        .collect();
    match holding[..] {
        [one] => Some(one),
        _ => None,
    }
}

fn worktree_of<'a>(dir: &str, worktrees: &'a [Worktree]) -> Option<&'a str> {
    worktrees
        .iter()
        .map(|tree| tree.path.as_str())
        .filter(|path| {
            dir == *path
                || dir
                    .strip_prefix(*path)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|path| path.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place<'a> {
    Said(&'a str),
    Assumed(&'a str),
    Unknown,
    Outside,
}

fn place<'a>(dir: &Dir, worktrees: &'a [Worktree]) -> Place<'a> {
    match dir {
        Dir::Said(dir) => worktree_of(dir, worktrees).map_or(Place::Outside, Place::Said),
        Dir::Assumed(dir) => worktree_of(dir, worktrees).map_or(Place::Unknown, Place::Assumed),
        Dir::Unknown => Place::Unknown,
    }
}

fn could_move(subcommand: &str, at: Place<'_>, moved: &Moved, home: Option<&str>) -> bool {
    if at == Place::Outside {
        return false;
    }
    match moved {
        Moved::Remote { .. } => MOVES_REMOTE.contains(&subcommand),
        Moved::Branch(_) => {
            let elsewhere = matches!((at, home), (Place::Said(dir), Some(home)) if dir != home);
            MOVES_NAMED_BRANCH.contains(&subcommand)
                || (MOVES_HEAD.contains(&subcommand) && !elsewhere)
        }
    }
}

fn rank(at: Place<'_>, home: Option<&str>) -> u8 {
    match (at, home) {
        (Place::Said(dir), Some(home)) if dir == home => 0,
        (Place::Assumed(dir), Some(home)) if dir == home => 1,
        _ => 2,
    }
}

fn best_rank(run: &ShellRun, moved: &Moved, worktrees: &[Worktree]) -> Option<u8> {
    let home = home(moved, worktrees);
    git_calls(run.command.as_deref()?, run.cwd.as_deref())
        .iter()
        .map(|call| (call, place(&call.dir, worktrees)))
        .filter(|(call, at)| could_move(&call.subcommand, *at, moved, home))
        .map(|(_, at)| rank(at, home))
        .min()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Ran(Authorship),
    Tied(Vec<i64>),
    NoGit,
}

pub fn pick(runs: &[ShellRun], moved: &Moved, worktrees: &[Worktree]) -> Pick {
    let ranked: Vec<(u8, &ShellRun)> = runs
        .iter()
        .filter_map(|run| best_rank(run, moved, worktrees).map(|rank| (rank, run)))
        .collect();
    let Some(best) = ranked.iter().map(|(rank, _)| *rank).min() else {
        return Pick::NoGit;
    };
    let top: Vec<&ShellRun> = ranked
        .iter()
        .filter(|(rank, _)| *rank == best)
        .map(|(_, run)| *run)
        .collect();
    let sessions: BTreeSet<i64> = top.iter().map(|run| run.session_id).collect();
    if sessions.len() > 1 {
        return Pick::Tied(sessions.into_iter().collect());
    }
    top.iter()
        .max_by_key(|run| (run.started, run.tool_use_id))
        .map_or(Pick::NoGit, |run| {
            Pick::Ran(Authorship::Shell {
                session: run.session_id,
                named_by: Some(run.tool_use_id),
            })
        })
}

pub async fn worktrees(git: &Git) -> Option<Vec<Worktree>> {
    match git.run(&["worktree", "list", "--porcelain"]).await {
        Ok(raw) => Some(parse_worktrees(&String::from_utf8_lossy(&raw))),
        Err(err) => {
            tracing::warn!(root = %git.root(), error = %err, "change record: the worktrees could not be listed");
            None
        }
    }
}

async fn runs_around(
    persist: &PersistHandle,
    root: &str,
    home: Option<&str>,
    shell: Window,
    placed: &Placed,
) -> Result<Vec<ShellRun>, PersistError> {
    let mut runs = persist
        .fleet()
        .shell_commands_running(root, shell.from, shell.to, placed)
        .await?;
    if let Some(home) = home.filter(|home| *home != root) {
        let seen: BTreeSet<i64> = runs.iter().map(|run| run.tool_use_id).collect();
        let more = persist
            .fleet()
            .shell_commands_running(home, shell.from, shell.to, placed)
            .await?;
        runs.extend(
            more.into_iter()
                .filter(|run| !seen.contains(&run.tool_use_id)),
        );
    }
    Ok(runs)
}

pub struct RefLook {
    pub who: Authorship,
    pub runs: Vec<ShellRun>,
    pub ran_git: bool,
    pub home: Option<String>,
}

pub async fn of_marked_move(
    persist: &PersistHandle,
    root: &str,
    marked: &Marked,
    shell: Window,
    placed: &Placed,
) -> Result<RefLook, PersistError> {
    let home = marked.ref_home.clone();
    Ok(RefLook {
        who: Authorship::Unknown {
            candidates: marked.candidates.clone(),
        },
        runs: runs_around(persist, root, home.as_deref(), shell, placed).await?,
        ran_git: true,
        home,
    })
}

pub async fn of_ref_move(
    persist: &PersistHandle,
    root: &str,
    (moved, worktrees): (&Moved, Option<&[Worktree]>),
    shell: Window,
    placed: &Placed,
) -> Result<RefLook, PersistError> {
    let Some(worktrees) = worktrees else {
        return Ok(RefLook {
            who: Authorship::Unknown {
                candidates: Vec::new(),
            },
            runs: Vec::new(),
            ran_git: false,
            home: None,
        });
    };
    let home = home(moved, worktrees);
    let runs = runs_around(persist, root, home, shell, placed).await?;
    let (who, ran_git) = match pick(&runs, moved, worktrees) {
        Pick::Ran(who) => (who, true),
        Pick::Tied(candidates) => (Authorship::Unknown { candidates }, true),
        Pick::NoGit => (from_shell_runs(&runs), false),
    };
    Ok(RefLook {
        who,
        runs,
        ran_git,
        home: home.map(str::to_owned),
    })
}

#[cfg(test)]
#[path = "author_ref_tests.rs"]
mod tests;
