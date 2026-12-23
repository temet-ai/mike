const PREFIXES: [&str; 5] = [
    "/tmp/",
    "/var/folders/",
    "/private/tmp/",
    "/private/var/folders/",
    "__",
];
const PARTS: [&str; 4] = ["/.cache/", "/.local/state/", "/warm/cwd", "{parent}"];
const EVAL_WORKTREES: &str = "/.local/state/temet-work-eval/state/worktrees/";
const KEPT_PARTS: [&str; 2] = ["/.local/state/temet-work/worktrees/", EVAL_WORKTREES];

fn closed(path: &str) -> String {
    format!("{}/", path.trim_end_matches('/'))
}

pub fn is_transient_folder(path: &str) -> bool {
    let text = closed(path);
    if PREFIXES.iter().any(|prefix| text.starts_with(prefix)) {
        return true;
    }
    PARTS.iter().any(|part| text.contains(part))
        && !KEPT_PARTS.iter().any(|part| text.contains(part))
}

pub fn home_takes_folder(path: &str) -> bool {
    !is_transient_folder(path) && !closed(path).contains(EVAL_WORKTREES)
}

#[cfg(test)]
#[path = "transient_tests.rs"]
pub(crate) mod tests;
