use super::*;
use crate::launch::fleet::leaves::judge::JudgeAnswer;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default()
}

fn criterion(id: &str, check: &str) -> CriterionText {
    CriterionText {
        id: id.to_owned(),
        text: format!("{id} holds"),
        check: check.to_owned(),
    }
}

fn ran(receipt: i64, commit: &str, began: i64, exit: i32) -> Ran {
    Ran {
        receipt: Some(receipt),
        command: "make test".to_owned(),
        commit: Some(commit.to_owned()),
        isolated: false,
        began_at: at(began),
        finished_at: Some(at(began + 5)),
        exit_code: Some(exit),
        is_trusted: true,
    }
}

fn revision(edits: &[i64]) -> Revision {
    Revision {
        commit: "new".to_owned(),
        landed_at: Some(at(100)),
        edited_at: edits.iter().map(|s| at(*s)).collect(),
    }
}

fn standing(runs: &[Ran], revision: &Revision) -> Standing {
    proofs(&[criterion("C1", "`make test` passes")], runs, revision)[0].standing
}

#[test]
fn a_check_on_the_files_that_were_committed_stands_for_the_commit() {
    let before_the_commit = [ran(1, "old", 50, 0)];
    assert_eq!(
        standing(&before_the_commit, &revision(&[40])),
        Standing::Passed
    );
}

#[test]
fn an_edit_after_the_check_makes_its_receipt_stale() {
    let before_the_edit = [ran(1, "old", 50, 0)];
    assert_eq!(
        standing(&before_the_edit, &revision(&[40, 60])),
        Standing::Stale
    );
    let after_a_later_edit = [ran(2, "new", 150, 0)];
    assert_eq!(
        standing(&after_a_later_edit, &revision(&[140])),
        Standing::Stale
    );
}

#[test]
fn an_isolated_check_stands_only_for_the_commit_it_checked_out() {
    let isolated = |commit| Ran {
        isolated: true,
        ..ran(1, commit, 150, 0)
    };
    assert_eq!(
        standing(&[isolated("new")], &revision(&[140])),
        Standing::Passed
    );
    assert_eq!(
        standing(&[isolated("old")], &revision(&[])),
        Standing::Stale
    );
}

#[test]
fn the_newest_run_on_the_revision_decides() {
    let runs = [ran(1, "new", 110, 0), ran(2, "new", 120, 1)];
    assert_eq!(standing(&runs, &revision(&[])), Standing::Failed);
    let fixed = [ran(1, "new", 110, 1), ran(2, "new", 120, 0)];
    assert_eq!(standing(&fixed, &revision(&[])), Standing::Passed);
}

#[test]
fn a_run_without_a_trusted_end_proves_nothing() {
    let unread = Ran {
        is_trusted: false,
        ..ran(1, "new", 110, 0)
    };
    assert_eq!(standing(&[unread], &revision(&[])), Standing::NotRun);
    let running = Ran {
        finished_at: None,
        exit_code: None,
        ..ran(1, "new", 110, 0)
    };
    assert_eq!(standing(&[running], &revision(&[])), Standing::Running);
    let hidden = Ran {
        command: "make test | tail -3".to_owned(),
        ..ran(1, "new", 110, 0)
    };
    assert_eq!(standing(&[hidden], &revision(&[])), Standing::NotRun);
}

#[test]
fn a_criterion_whose_check_is_prose_has_no_proof_to_miss() {
    let found = proofs(
        &[criterion("C1", "A person reads the page.")],
        &[],
        &revision(&[]),
    );
    assert!(found.is_empty() && complete(&found));
}

fn passing(criteria: &[&str]) -> JudgeAnswer {
    JudgeAnswer {
        verdict: JudgeVerdict::Pass,
        criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
        sha: "new".to_owned(),
        evidence_read: vec!["the diff".to_owned()],
        needed: None,
        observation: "It looks done.".to_owned(),
        checks: Vec::new(),
    }
}

#[test]
fn a_pass_never_stands_over_a_failed_check_of_one_of_its_criteria() {
    let criteria = [criterion("C1", "`make test`"), criterion("C2", "read it")];
    let failing = proofs(&criteria, &[ran(7, "new", 110, 2)], &revision(&[]));
    let held = held_to(passing(&["C1", "C2"]), &failing);
    assert_eq!(held.verdict, JudgeVerdict::Fail);
    assert_eq!(held.criteria, ["C1"]);
    let needed = held.needed.unwrap_or_default();
    assert!(
        needed.contains("receipt 7") && needed.contains("exit 2"),
        "{needed}"
    );
    assert_eq!(
        held_to(passing(&["C2"]), &failing).verdict,
        JudgeVerdict::Pass
    );
}

#[test]
fn a_bash_run_reads_its_exit_code_from_what_it_printed() {
    let row = |is_error, text: &str| TreeResultRow {
        use_id: 1,
        seat: None,
        session_uuid: None,
        command: Some("make test".to_owned()),
        started_at: Some(at(1)),
        finished_at: Some(at(2)),
        is_error: Some(is_error),
        content: Some(serde_json::json!(text)),
    };
    let exit = |is_error, text| ran_in_bash(row(is_error, text)).and_then(|r| r.exit_code);
    assert_eq!(exit(false, "ok"), Some(0));
    assert_eq!(exit(true, "Exit code 101\nfailed"), Some(101));
    assert_eq!(exit(true, "Command timed out"), None);
}

#[test]
fn the_paths_of_a_patch_are_its_new_names() {
    let patch = "diff --git a/old.rs b/new.rs\n+x\ndiff --git a/b.rs b/b.rs\n".to_owned();
    assert_eq!(paths_in(&[patch]), ["b.rs", "new.rs"]);
}
