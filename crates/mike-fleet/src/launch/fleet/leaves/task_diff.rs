use crate::launch::fleet::events::{EventKind, FleetEvent};
use crate::launch::fleet::watch::git;
use crate::llm::decisions::text::{head_chars, tail_chars};

pub const PATCH_BYTES: usize = 1 << 20;
pub const EXCERPT_CHARS: usize = 6_000;
pub const EXCERPT_CHARS_IN_ALL: usize = 18_000;

pub fn commits_of(events: &[FleetEvent], task: &str, reported: &str) -> Vec<String> {
    let mut landed: Vec<&FleetEvent> = events
        .iter()
        .filter(|e| e.kind == EventKind::CommitLanded && e.task.as_deref() == Some(task))
        .collect();
    landed.sort_by_key(|e| (e.occurred_at, e.id));
    let shas = landed
        .into_iter()
        .filter_map(|e| e.payload.get("sha").and_then(serde_json::Value::as_str));
    let mut commits: Vec<String> = Vec::new();
    for sha in shas.chain([reported]) {
        if !commits.iter().any(|known| known == sha) {
            commits.push(sha.to_string());
        }
    }
    commits
}

pub async fn patches_of(repo: &str, commits: &[String]) -> Vec<String> {
    let share = PATCH_BYTES / commits.len().max(1);
    let mut patches = Vec::with_capacity(commits.len());
    for sha in commits {
        let patch = patch_of(repo, sha, share).await;
        if !patch.is_empty() {
            patches.push(patch);
        }
    }
    patches
}

pub(super) async fn patch_of(repo: &str, sha: &str, limit: usize) -> String {
    let args = [
        "show",
        "--no-color",
        "--stat",
        "--patch",
        "--format=%H %s",
        "--end-of-options",
        sha,
    ];
    let Some(raw) = git(repo, &args, None).await else {
        return String::new();
    };
    let text = String::from_utf8_lossy(&raw).into_owned();
    if text.len() <= limit {
        return text;
    }
    let end = (0..=limit)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    format!(
        "{}\n[the patch is longer than {limit} bytes; the rest is in commit {sha}]",
        &text[..end]
    )
}

pub fn excerpt(patches: &[String]) -> String {
    let Some((reported, earlier)) = patches.split_last() else {
        return String::new();
    };
    let left = EXCERPT_CHARS_IN_ALL - EXCERPT_CHARS;
    let share = EXCERPT_CHARS.min(left / earlier.len().max(1));
    earlier
        .iter()
        .map(|patch| cut(patch, share))
        .chain([cut(reported, EXCERPT_CHARS)])
        .collect::<Vec<_>>()
        .join("\n")
}

fn cut(patch: &str, share: usize) -> String {
    if patch.chars().count() <= share {
        return patch.to_owned();
    }
    let tail = share / 3;
    format!(
        "{}\n... diff cut here ...\n{}",
        head_chars(patch, share - tail),
        tail_chars(patch, tail)
    )
}

#[cfg(test)]
#[path = "task_diff_tests.rs"]
mod tests;
