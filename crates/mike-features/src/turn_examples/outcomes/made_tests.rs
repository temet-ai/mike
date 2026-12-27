use super::{Made, Row};
use crate::analysis::judge::cues::Fact;
use crate::dossier::turn_receipts::effect::ShipKind;

fn row(command: &str, output: &str) -> Row {
    Row {
        turn_id: 9,
        use_id: 71,
        tool_name: "Bash".to_owned(),
        file_path: None,
        command: Some(command.to_owned()),
        script: None,
        by_an_agent: false,
        is_alone: true,
        is_error: Some(false),
        result_text: Some(output.to_owned()),
        took_ms: Some(900),
        commit_events: Vec::new(),
        push_events: Vec::new(),
        unnamed_commits: vec![5],
        unnamed_pushes: Vec::new(),
        likely_moved_a_ref: false,
        has_a_doubtful_move: false,
    }
}

fn made(row: Row) -> (Vec<ShipKind>, bool) {
    let mut made = Made::default();
    made.add(row);
    (made.shipped(), made.has_a_doubtful_move)
}

#[test]
fn an_unnamed_commit_counts_only_for_the_call_that_ran_git_commit() {
    let quiet = "git -C /x commit -qm x && git -C /x log --oneline -1";
    assert_eq!(
        made(row(quiet, "1a2b3c4 x")),
        (vec![ShipKind::Commit], false)
    );
    for other in [
        "git log --oneline -1",
        "echo 'git commit -m x'; git log --oneline -1",
        "echo git commit; git log --oneline -1",
        "ssh host 'git commit -qm x; git log --oneline -1'",
        "cat <<'EOF'\ngit commit -m x\nEOF\ngit log --oneline -1",
        "git commit --dry-run; git log --oneline -1",
        "git pull -q; git commit -qm x; git log --oneline -1",
        "git push -q; git log --oneline -1",
    ] {
        assert_eq!(made(row(other, "1a2b3c4 x")), (Vec::new(), true), "{other}");
    }
}

#[test]
fn failed_or_empty_commits_leave_the_move_in_doubt() {
    let mut failed = row("git commit -qm x && git log --oneline -1", "1a2b3c4 x");
    failed.is_error = Some(true);
    assert_eq!(made(failed), (Vec::new(), true));

    let empty = "nothing to commit, working tree clean\n1a2b3c4 x";
    for cmd in [
        "git commit -qm x; git log --oneline -1",
        "git commit -qm x && git log --oneline -1",
    ] {
        assert_eq!(made(row(cmd, empty)), (Vec::new(), true));
    }
}

fn push(command: &str, output: &str) -> Row {
    let mut pushed = row(command, output);
    pushed.unnamed_pushes = std::mem::take(&mut pushed.unnamed_commits);
    pushed
}

fn stays_open(row: Row) {
    let mut seen = Made::default();
    seen.add(row);
    assert!(seen.has_a_doubtful_move);
    assert!(seen.calls[0].git_events.is_empty());
    assert!(seen.shipped().is_empty());
    assert!(seen.outcome(1, Fact::Shipment).is_err());
}

#[test]
fn a_push_must_show_a_remote_update() {
    let done = "   4e024c5..1a2b3c4  main -> main";
    let cmd = "git push -u origin main";
    assert_eq!(made(push(cmd, done)), (vec![ShipKind::Push], false));
    for output in [
        "Everything up-to-date\n1a2b3c4 x",
        "error: failed to push some refs\n1a2b3c4 x",
        " ! [rejected] main -> main\n1a2b3c4",
        "1a2b3c4 x",
    ] {
        stays_open(push("git push -q && git log --oneline -1", output));
    }
    for command in [
        "git push -q; git log --oneline -1",
        "git push -q 2>&1 | tail -3; git log --oneline -1",
        "git push -n",
        "git push -un origin main",
        "git push --dry-run",
        "git push '--dry-run'",
        "git push --dry",
        "git push $flags",
        "git push | cat",
        "git push || true",
        "git push &",
    ] {
        stays_open(push(command, done));
    }
}

#[test]
fn git_steps_with_uncertain_execution_or_dry_runs_supply_no_proof() {
    let printed = "[main 1a2b3c4] x";
    for command in [
        "false && git commit -m x; git log --oneline -1",
        "f() { git commit -m x; }; git log --oneline -1",
        "if false; then git commit -m x; fi; git log --oneline -1",
        "git status # && git commit -m x",
        "git commit -qm x || git log --oneline -1",
        "git commit -qm x | cat",
        "git commit -qm x &",
        "git commit --porcelain",
        "git commit --short",
        "git commit --long",
        "git commit --branch",
        "git commit '--porcelain'",
        "git commit --dry-run",
        "git -C /x commit --dry",
        "git commit --help",
        "git commit $flags",
    ] {
        stays_open(row(command, printed));
    }
    let call = crate::dossier::turn_receipts::Call {
        hides_its_exit_code: true,
        ..row("git commit -m x", printed).call()
    };
    assert!(!super::made_the_move_it_shows(&call, ShipKind::Commit));
}
