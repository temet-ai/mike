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

#[test]
fn git_calls_a_cd_in_parentheses_ends_with_them() {
    for (command, folder) in [
        ("cd /wt; (cd sub; ls); cd -; git commit", "/w/a"),
        ("(cd /other && git fetch) ; git commit", "/w/a"),
        ("X=$(cd /other && pwd); git commit", "/w/a"),
        ("case $x in a) ls ;; esac; git commit", "/w/a"),
    ] {
        let calls = git_calls(command, Some("/w/a"));
        assert_eq!(calls.last(), Some(&assumed(folder, "commit")), "{command}");
    }
}

#[test]
fn git_calls_a_cd_in_a_loop_or_a_condition_counts() {
    let last = |command: &str| git_calls(command, Some("/w/a")).pop();
    let unknown = Some(GitCall {
        dir: Dir::Unknown,
        subcommand: "commit".to_owned(),
    });
    for command in [
        "cd /wt; for d in a b; do cd $d; ls; cd -; done; git commit",
        "cd /wt; if true; then ls; fi; git commit",
        "if cd /wt; then git commit; fi",
        "{ cd /wt; ls; }; git commit",
    ] {
        assert_eq!(last(command), Some(said("/wt", "commit")), "{command}");
    }
    for command in [
        "if [ -d /wt ]; then cd /wt; fi; git commit",
        "for d in /x /y; do cd $d; done; git commit",
        "if [ -d /wt ]; then cd /wt; fi; cd -; git commit",
    ] {
        assert_eq!(last(command), unknown, "{command}");
    }
}

fn unknown(subcommand: &str) -> GitCall {
    GitCall {
        dir: Dir::Unknown,
        subcommand: subcommand.to_owned(),
    }
}

#[test]
fn git_calls_each_branch_starts_where_its_block_started() {
    let here = |subcommand: &str| assumed("/w/a", subcommand);
    let there = |subcommand: &str| said("/wt", subcommand);
    for (command, calls) in [
        (
            "if [ -d /wt ]; then cd /wt; git pull; else git worktree add /wt; git commit; fi; git push",
            vec![
                there("pull"),
                here("worktree"),
                here("commit"),
                unknown("push"),
            ],
        ),
        (
            "if a; then cd /wt; elif b; then git add .; fi",
            vec![here("add")],
        ),
        (
            "case $x in a) cd /wt; git add .;; b|cd) git commit;; esac; git push",
            vec![there("add"), here("commit"), unknown("push")],
        ),
        (
            "case $x in\n (a) cd /wt; git add .;;\n (b) git commit;;\nesac",
            vec![there("add"), here("commit")],
        ),
        (
            "if [ -d /wt ]; then cd /wt; else git worktree add /wt; cd /wt; fi; git commit",
            vec![here("worktree"), there("commit")],
        ),
        (
            "cd /w/a; if a; then cd /wt; else cd /w/a; fi; git commit",
            vec![unknown("commit")],
        ),
        (
            "for t in x y; do cd /w/a/$t; make; cd /w/a; done; git commit",
            vec![here("commit")],
        ),
    ] {
        assert_eq!(git_calls(command, Some("/w/a")), calls, "{command}");
    }
}

#[test]
fn git_calls_a_function_body_does_not_move_the_command_after_it() {
    for command in [
        "gc() { cd /wt && git status; }; git commit",
        "gc() {\n  cd /wt\n  git status\n}\ngit commit",
        "function gc { cd /wt; git status; }; git commit",
        "function gc() { cd /wt; { git status; }; }; git commit",
    ] {
        assert_eq!(
            git_calls(command, Some("/w/a")),
            [said("/wt", "status"), assumed("/w/a", "commit")],
            "{command}"
        );
    }
}

#[test]
fn git_calls_a_case_inside_parentheses_does_not_end_them() {
    assert_eq!(
        git_calls(
            "(cd /wt; case $x in a) git commit;; esac; git push); git status",
            Some("/w/a")
        ),
        [
            said("/wt", "commit"),
            said("/wt", "push"),
            assumed("/w/a", "status")
        ]
    );
}

#[test]
fn git_calls_a_comment_hides_nothing_after_its_line() {
    for command in [
        "cd /wt\n# don't touch main\ngit commit -m 'x'",
        "(cd /wt # 1) the stage\ngit commit -m 'fix #12')",
        "cd /wt; echo a#b $# ${#x}; git commit",
    ] {
        assert_eq!(
            git_calls(command, Some("/w/a")),
            [said("/wt", "commit")],
            "{command}"
        );
    }
}

#[test]
fn git_calls_a_number_sign_in_nested_quotes_starts_no_comment() {
    let calls = |command: &str| -> Vec<String> {
        git_calls(command, Some("/w/a"))
            .into_iter()
            .map(|call| call.subcommand)
            .collect()
    };
    for command in [
        r#"git commit -m "$(echo "fix: thing #12")" && git push"#,
        r#"git commit -m "$(printf '%s' "it's #1 (of 2)" $(date))" && git push"#,
        r#"git commit -m "costs \$(5 #1" && git push"#,
    ] {
        assert_eq!(calls(command), ["commit", "push"], "{command}");
    }
}
