use super::is_transient_folder;

pub(crate) const CASES: [(&str, bool); 20] = [
    ("/tmp/claude-1000/x/scratchpad", true),
    ("/tmp", true),
    ("/private/tmp/claude-501/s/1/scratchpad/repo", true),
    ("/var/folders/ab/T/x", true),
    (
        "/home/u/.claude/.cache/tmp/claude-1000/s/1/scratchpad",
        true,
    ),
    ("/home/u/.cache/uv/x", true),
    ("/home/u/.local/state/mike/seats/a", true),
    ("/home/u/.local/state/ask-kit/warm/cwd", true),
    ("/home/u/.local/state/temet-work/worktrees/mike/2", false),
    (
        "/home/u/.local/state/temet-work/worktrees/mike/2/crates",
        false,
    ),
    (
        "/home/u/.local/state/temet-work-eval/state/worktrees/mike/1",
        false,
    ),
    (
        "/home/u/.local/state/temet-work-eval/state/worktrees/mike/1/crates",
        false,
    ),
    (
        "/home/u/.local/state/temet-work-eval/state/readers/mike",
        true,
    ),
    (
        "/tmp/.local/state/temet-work-eval/state/worktrees/mike/1",
        true,
    ),
    ("/srv/warm/cwd/x", true),
    ("/runner/{parent}/{repo}", true),
    ("__probe__", true),
    ("/mnt/data/projects/temet/temet-proxy", false),
    ("/home/u/projects/tmp/x", false),
    ("/Users/d/projects/mike", false),
];

#[test]
fn transient_folder_cases() {
    for (path, transient) in CASES {
        assert_eq!(is_transient_folder(path), transient, "{path}");
    }
}
