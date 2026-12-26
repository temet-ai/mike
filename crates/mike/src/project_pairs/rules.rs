use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use crate::store::persistence::project_merge_candidates::MergeCandidate;

pub(crate) const VERSION: &str = "project_pair_v1";
const WORKTREES: &str = "/.claude/worktrees/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Settled {
    Same { rule: &'static str, because: String },
    Different { rule: &'static str },
}

pub(crate) fn canonical_remote(url: &str) -> String {
    let lower = url.trim().to_lowercase();
    let (has_scheme, rest) = match lower.split_once("://") {
        Some((_, rest)) => (true, rest),
        None => (false, lower.as_str()),
    };
    let rest = match rest.split_once('@') {
        Some((user, host)) if !user.contains('/') => host,
        _ => rest,
    };
    let path = if has_scheme {
        rest.to_owned()
    } else {
        rest.replacen(':', "/", 1)
    };
    let path = path.trim_end_matches('/');
    path.strip_suffix(".git").unwrap_or(path).to_owned()
}

fn remotes(project: &MergeCandidate) -> BTreeSet<String> {
    project
        .origin_urls
        .iter()
        .map(|url| canonical_remote(url))
        .filter(|url| !url.is_empty())
        .collect()
}

pub(crate) fn is_worktree_of(folder: &str, repository: &str) -> bool {
    folder
        .strip_prefix(repository.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix(WORKTREES))
        .is_some_and(|name| !name.is_empty())
}

pub(crate) fn settled(a: &MergeCandidate, b: &MergeCandidate) -> Option<Settled> {
    let (first, second) = (remotes(a), remotes(b));
    if let Some(shared) = first.intersection(&second).next() {
        return Some(Settled::Same {
            rule: "one_remote",
            because: format!("Both have the remote {shared}"),
        });
    }
    if is_worktree_of(&a.project_path, &b.project_path)
        || is_worktree_of(&b.project_path, &a.project_path)
    {
        return Some(Settled::Same {
            rule: "worktree_folder",
            because: "One is a worktree folder of the other".to_owned(),
        });
    }
    (!first.is_empty() && !second.is_empty()).then_some(Settled::Different {
        rule: "other_remotes",
    })
}

fn last_segment(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

fn follows(a: &str, b: &str, with: char) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.strip_prefix(short.trim_end_matches('/'))
        .is_some_and(|rest| rest.starts_with(with))
}

struct Likeness {
    name: bool,
    folder: bool,
    suffixed: bool,
    inside: bool,
}

fn likeness(a: &MergeCandidate, b: &MergeCandidate) -> Likeness {
    Likeness {
        name: !a.display_name.is_empty() && a.display_name == b.display_name,
        folder: last_segment(&a.project_path) == last_segment(&b.project_path),
        suffixed: follows(&a.project_path, &b.project_path, '-'),
        inside: follows(&a.project_path, &b.project_path, '/'),
    }
}

pub(crate) fn strength(a: &MergeCandidate, b: &MergeCandidate) -> u8 {
    match settled(a, b) {
        Some(Settled::Same { .. }) => return u8::MAX,
        Some(Settled::Different { .. }) => return 0,
        None => {}
    }
    let like = likeness(a, b);
    4 * u8::from(like.name)
        + 4 * u8::from(like.folder)
        + 2 * u8::from(like.suffixed)
        + u8::from(like.inside)
}

pub(crate) fn numbers(a: &MergeCandidate, b: &MergeCandidate) -> Value {
    let like = likeness(a, b);
    let flag = |yes: bool| f64::from(u8::from(yes));
    let known = usize::from(!a.origin_urls.is_empty()) + usize::from(!b.origin_urls.is_empty());
    let days = (a.last_seen - b.last_seen).num_days().unsigned_abs();
    json!({
        "same_name": flag(like.name),
        "same_folder_name": flag(like.folder),
        "name_with_a_suffix": flag(like.suffixed),
        "one_inside_the_other": flag(like.inside),
        "remotes_known": known as f64 / 2.0,
        "days_apart": (days as f64).ln_1p() / 6.0,
    })
}

pub(crate) fn pair_key(a: Uuid, b: Uuid) -> String {
    format!("pair:{}/{}", a.min(b), a.max(b))
}

pub(crate) fn family(a: &MergeCandidate, b: &MergeCandidate) -> String {
    let remote = remotes(a).into_iter().chain(remotes(b)).min();
    let name = || last_segment(&b.project_path).to_lowercase();
    format!("repository:{}", remote.unwrap_or_else(name))
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
