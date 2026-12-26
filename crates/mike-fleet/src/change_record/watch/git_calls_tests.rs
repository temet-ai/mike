use super::{Dir, GitCall, git_calls};

fn said(dir: &str, subcommand: &str) -> GitCall {
    GitCall {
        dir: Dir::Said(dir.to_owned()),
        subcommand: subcommand.to_owned(),
    }
}

fn assumed(dir: &str, subcommand: &str) -> GitCall {
    GitCall {
        dir: Dir::Assumed(dir.to_owned()),
        subcommand: subcommand.to_owned(),
    }
}

#[test]
fn git_calls_compound_command_through_a_worktree_places_each_call_there() {
    let command = "cd /w/a/.claude/worktrees/r && git add -A crates docs && git status --short && git commit -q -F - <<'EOF'\n\
injected_blocks rows carry the captured request id (#642)\n\
\n\
git push and git reset in a message are not commands.\n\
EOF\n\
git fetch -q origin && git log --oneline HEAD..origin/main | head; git rebase -q origin/main && git push -q origin HEAD:main && git log --oneline -1";
    let wt = "/w/a/.claude/worktrees/r";
    assert_eq!(
        git_calls(command, Some("/w/a")),
        vec![
            said(wt, "add"),
            said(wt, "status"),
            said(wt, "commit"),
            said(wt, "fetch"),
            said(wt, "log"),
            said(wt, "rebase"),
            said(wt, "push"),
            said(wt, "log"),
        ]
    );
}

#[test]
fn git_calls_without_cd_assume_the_session_folder() {
    assert_eq!(
        git_calls(
            "scripts/cx nextest run -p mike-fleet && git commit -qam 'tests; then git push' && git push -q origin main",
            Some("/w/a")
        ),
        vec![assumed("/w/a", "commit"), assumed("/w/a", "push")]
    );
}

#[test]
fn git_calls_a_long_command_naming_the_checkout_without_git_has_none() {
    assert_eq!(
        git_calls(
            "cd /w/a && timeout 5400 scripts/deploy-infra > /tmp/d.log 2>&1; echo \"exit $?\"; tail -12 /tmp/d.log",
            Some("/w/a")
        ),
        vec![]
    );
}

#[test]
fn git_calls_dash_c_relative_and_wrappers_resolve_the_folder() {
    assert_eq!(
        git_calls(
            "GIT_PAGER=cat timeout -k 5 60 git -C ../b -c core.x=y push; env A=1 git -C \"/w/with space\" commit",
            Some("/w/a")
        ),
        vec![assumed("/w/b", "push"), said("/w/with space", "commit")]
    );
}

#[test]
fn git_calls_a_folder_that_cannot_be_read_is_unknown() {
    let unknown = |subcommand: &str| GitCall {
        dir: Dir::Unknown,
        subcommand: subcommand.to_owned(),
    };
    assert_eq!(
        git_calls(
            "cd $WT && git commit -m x; git --git-dir=/x/.git push",
            Some("/w/a")
        ),
        vec![unknown("commit"), unknown("push")]
    );
    assert_eq!(git_calls("git pull", None), vec![unknown("pull")]);
}

#[test]
fn git_calls_after_cd_dash_run_in_the_folder_the_command_was_in_before() {
    let wt = "/w/a/.claude/worktrees/r";
    let command = format!(
        "cd {wt}; S=/tmp/s\ncd crates/mike/tests; git diff -U0 . | head; cd - >/dev/null\ngit add -A; git commit -q -m x; cd -; git status"
    );
    let inside = format!("{wt}/crates/mike/tests");
    assert_eq!(
        git_calls(&command, Some("/w/a")),
        vec![
            said(&inside, "diff"),
            said(wt, "add"),
            said(wt, "commit"),
            said(&inside, "status"),
        ]
    );
    let nowhere = GitCall {
        dir: Dir::Unknown,
        subcommand: "commit".to_owned(),
    };
    assert_eq!(git_calls("cd - && git commit", Some("/w/a")), [nowhere]);
}

#[test]
fn git_calls_after_popd_run_in_the_folder_pushd_left() {
    let command = "pushd /w/b >/dev/null && git fetch && pushd sub && git status; popd; git commit -qam x; popd; git push";
    assert_eq!(
        git_calls(command, Some("/w/a")),
        vec![
            said("/w/b", "fetch"),
            said("/w/b/sub", "status"),
            said("/w/b", "commit"),
            assumed("/w/a", "push"),
        ]
    );
}
