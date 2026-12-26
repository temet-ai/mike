use chrono::{Duration, Utc};

use super::{Moved, Pick, Worktree, home, parse_worktrees, pick};
use crate::change_record::ShellRun;
use crate::change_record::watch::author::Authorship;

const MAIN: &str = "/w/a";
const REMINDERS: &str = "/w/a/.claude/worktrees/reminders";
const OTHER: &str = "/w/a/.claude/worktrees/other";

fn trees() -> Vec<Worktree> {
    parse_worktrees(&format!(
        "worktree {MAIN}\nHEAD 1111\nbranch refs/heads/main\n\n\
         worktree {REMINDERS}\nHEAD 7c50\nbranch refs/heads/fix/blocks\n\n\
         worktree {OTHER}\nHEAD 2222\nbranch refs/heads/fix/other\n\n\
         worktree /w/a/.claude/worktrees/deploy\nHEAD 1111\ndetached\n"
    ))
}

fn run(session_id: i64, command: &str, started_secs_ago: i64) -> ShellRun {
    ShellRun {
        session_id,
        tool_use_id: session_id * 100 + started_secs_ago,
        started: Utc::now() - Duration::seconds(started_secs_ago),
        finished: None,
        names_checkout: command.contains(MAIN) && !command.contains(".claude/worktrees"),
        command: Some(command.to_owned()),
        cwd: Some(MAIN.to_owned()),
    }
}

fn deploy(session_id: i64) -> ShellRun {
    run(
        session_id,
        &format!(
            "cd {MAIN} && timeout 5400 scripts/deploy-infra > /tmp/d.log 2>&1; echo \"exit $?\""
        ),
        2800,
    )
}

fn ran(session: i64, tool_use_id: i64) -> Pick {
    Pick::Ran(Authorship::Shell {
        session,
        named_by: Some(tool_use_id),
    })
}

#[test]
fn parse_worktrees_reads_each_path_head_and_branch() {
    let trees = trees();
    assert_eq!(trees.len(), 4);
    assert_eq!(trees[1].path, REMINDERS);
    assert_eq!(trees[1].head.as_deref(), Some("7c50"));
    assert_eq!(trees[1].branch.as_deref(), Some("fix/blocks"));
    assert_eq!(trees[3].branch, None);
}

#[test]
fn home_of_a_branch_is_where_it_is_checked_out_and_of_a_push_where_head_is_the_tip() {
    let trees = trees();
    assert_eq!(
        home(&Moved::Branch("fix/blocks".into()), &trees),
        Some(REMINDERS)
    );
    assert_eq!(
        home(&Moved::Remote { tip: "7c50".into() }, &trees),
        Some(REMINDERS)
    );
    assert_eq!(home(&Moved::Remote { tip: "1111".into() }, &trees), None);
    assert_eq!(home(&Moved::Branch("gone".into()), &trees), None);
}

#[test]
fn pick_commit_and_push_from_a_linked_worktree_names_the_session_that_ran_them() {
    let author = run(
        7,
        &format!(
            "cd {REMINDERS} && git add -A crates && git commit -q -F - <<'EOF'\nfix\nEOF\ngit fetch -q origin && git rebase -q origin/main && git push -q origin HEAD:main"
        ),
        1,
    );
    let runs = [deploy(4), author];
    let trees = trees();
    assert_eq!(
        pick(&runs, &Moved::Branch("fix/blocks".into()), &trees),
        ran(7, 701)
    );
    assert_eq!(
        pick(&runs, &Moved::Remote { tip: "7c50".into() }, &trees),
        ran(7, 701)
    );
}

#[test]
fn pick_commit_by_a_long_compound_command_beats_a_bystander_naming_the_checkout() {
    let author = run(
        7,
        "scripts/cx nextest run -p mike-fleet && git add -A && git commit -qm 'tests run' && git push -q origin main",
        90,
    );
    let runs = [deploy(4), author];
    let trees = trees();
    assert_eq!(
        pick(&runs, &Moved::Branch("main".into()), &trees),
        ran(7, 790)
    );
    assert_eq!(
        pick(&runs, &Moved::Remote { tip: "1111".into() }, &trees),
        ran(7, 790)
    );
}

#[test]
fn pick_commit_in_one_worktree_is_not_given_to_a_session_committing_in_another() {
    let here = run(7, &format!("cd {REMINDERS} && git commit -qam a"), 3);
    let there = run(9, &format!("cd {OTHER} && git commit -qam b"), 2);
    let runs = [here, there];
    let trees = trees();
    assert_eq!(
        pick(&runs, &Moved::Branch("fix/blocks".into()), &trees),
        ran(7, 703)
    );
    assert_eq!(
        pick(&runs, &Moved::Branch("fix/other".into()), &trees),
        ran(9, 902)
    );
}

#[test]
fn pick_two_sessions_pushing_from_the_same_place_are_tied_and_no_git_falls_back() {
    let trees = trees();
    let runs = [
        run(7, "git push -q origin main", 3),
        run(9, "git pull --rebase && git push", 2),
    ];
    assert_eq!(
        pick(&runs, &Moved::Remote { tip: "1111".into() }, &trees),
        Pick::Tied(vec![7, 9])
    );
    assert_eq!(
        pick(&[deploy(4)], &Moved::Branch("main".into()), &trees),
        Pick::NoGit
    );
    let elsewhere = run(5, "cd /elsewhere/repo && git commit -qam x", 1);
    assert_eq!(
        pick(&[elsewhere], &Moved::Branch("main".into()), &trees),
        Pick::NoGit
    );
}

#[test]
fn pick_a_push_beside_another_sessions_pull_is_open_unless_the_tip_is_where_it_was_pushed() {
    let trees = trees();
    let pushed = run(7, "git push -q origin main", 3);
    let pulled = run(9, &format!("cd {OTHER} && git pull -q"), 2);
    let two_trees_hold_it = Moved::Remote { tip: "1111".into() };
    assert_eq!(
        pick(
            &[pushed.clone(), pulled.clone()],
            &two_trees_hold_it,
            &trees
        ),
        Pick::Tied(vec![7])
    );
    assert_eq!(pick(&[pushed], &two_trees_hold_it, &trees), ran(7, 703));
    let at_home = run(7, &format!("cd {REMINDERS} && git push -q"), 3);
    let one_tree_holds_it = Moved::Remote { tip: "7c50".into() };
    assert_eq!(
        pick(&[at_home, pulled.clone()], &one_tree_holds_it, &trees),
        ran(7, 703)
    );
    assert_eq!(pick(&[pulled], &two_trees_hold_it, &trees), Pick::NoGit);
}
