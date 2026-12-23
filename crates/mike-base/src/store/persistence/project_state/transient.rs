const PREFIXES: [&str; 5] = [
    "/tmp/",
    "/var/folders/",
    "/private/tmp/",
    "/private/var/folders/",
    "__",
];
const PARTS: [&str; 4] = ["/.cache/", "/.local/state/", "/warm/cwd", "{parent}"];
const KEPT_PARTS: [&str; 2] = [
    "/.local/state/temet-work/worktrees/",
    "/.local/state/temet-work-eval/state/worktrees/",
];

pub fn is_transient_folder(path: &str) -> bool {
    let text = format!("{}/", path.trim_end_matches('/'));
    if PREFIXES.iter().any(|prefix| text.starts_with(prefix)) {
        return true;
    }
    PARTS.iter().any(|part| text.contains(part))
        && !KEPT_PARTS.iter().any(|part| text.contains(part))
}

#[cfg(test)]
#[path = "transient_tests.rs"]
pub(crate) mod tests;
