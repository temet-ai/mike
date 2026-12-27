use chrono::Duration;

use super::*;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default()
}

fn receipt(id: i64, state: &str, exit: i32, output: &str) -> Receipt {
    let began_at = at(id * 100);
    Receipt {
        row: TreeCheckRow {
            id,
            run_id: "run#command:abc".into(),
            state: state.into(),
            state_after: Some(state.into()),
            command: "make check".into(),
            started_at: began_at,
            finished_at: Some(began_at + Duration::seconds(10)),
            exit_code: Some(exit),
            output: output.into(),
            askers: Vec::new(),
            told: Vec::new(),
        },
        began_at,
    }
}

fn between(edited: &[&str], commands: &[&str]) -> Between {
    let owned = |all: &[&str]| all.iter().map(|s| (*s).to_owned()).collect();
    Between {
        edited: owned(edited),
        commands: owned(commands),
    }
}

const LOCKED: &str = "error: artifacts folder: No such file or directory";

#[test]
fn a_pass_on_untouched_files_and_machine_shows_the_retry_was_right() {
    let (failed, next) = (receipt(1, "a", 1, LOCKED), receipt(2, "a", 0, ""));
    let untouched = between(&[], &["git status"]);
    assert_eq!(
        settle(&failed, &next, &untouched),
        Settled::Step(Action::Retry)
    );
}

#[test]
fn a_machine_change_that_names_what_failed_shows_the_environment_was_at_fault() {
    let (failed, next) = (receipt(1, "a", 1, LOCKED), receipt(2, "a", 0, ""));
    let linked = between(&[], &["ln -s /srv/artifacts artifacts"]);
    assert_eq!(
        settle(&failed, &next, &linked),
        Settled::Step(Action::FixEnvironment)
    );
    let elsewhere = between(&[], &["mkdir /srv/other"]);
    assert_eq!(
        settle(&failed, &next, &elsewhere),
        Settled::Step(Action::Retry)
    );
    let unrelated = between(&[], &["docker compose up"]);
    assert!(matches!(
        settle(&failed, &next, &unrelated),
        Settled::Open(_)
    ));
}

#[test]
fn an_edit_of_a_file_the_failure_names_shows_the_code_was_at_fault() {
    let failed = receipt(1, "a", 1, "FAIL mike launch::parser::tests::reads_commas");
    let next = receipt(2, "b", 0, "");
    let fixed = between(&["src/launch/parser.rs"], &["git diff"]);
    assert_eq!(
        settle(&failed, &next, &fixed),
        Settled::Step(Action::FixCode)
    );
    let elsewhere = between(&["docs/guide.md"], &[]);
    assert!(matches!(
        settle(&failed, &next, &elsewhere),
        Settled::Open(_)
    ));
}

#[test]
fn mixed_or_unseen_changes_and_a_second_failure_settle_nothing() {
    let failed = receipt(1, "a", 1, LOCKED);
    let passes = receipt(2, "b", 0, "");
    let both = between(&["artifacts.rs"], &["docker compose up"]);
    assert!(matches!(settle(&failed, &passes, &both), Settled::Open(_)));
    let nothing_seen = between(&[], &[]);
    assert!(matches!(
        settle(&failed, &passes, &nothing_seen),
        Settled::Open(_)
    ));
    let fails_again = receipt(2, "a", 1, LOCKED);
    assert_eq!(
        settle(&failed, &fails_again, &nothing_seen),
        Settled::Not(Action::Retry)
    );
    let another = receipt(2, "a", 1, "error: no space left");
    assert!(matches!(
        settle(&failed, &another, &nothing_seen),
        Settled::Open(_)
    ));
}

#[test]
fn a_retry_that_fails_on_something_else_is_no_retry_that_helped() {
    let mut failed = receipt(1, "a", 1, "FAIL mike launch::parser::tests::reads_commas");
    let next = receipt(2, "a", 1, "FAIL mike launch::writer::tests::writes");
    failed.row.command = "nextest run --no-fail-fast".into();
    assert!(matches!(
        settle(&failed, &next, &between(&[], &[])),
        Settled::Open(_)
    ));
}

#[test]
fn a_failure_is_paired_with_the_next_run_of_its_check_and_sees_only_earlier_runs() {
    let receipts = [
        receipt(1, "a", 0, ""),
        receipt(2, "b", 1, LOCKED),
        receipt(3, "b", 1, LOCKED),
        receipt(4, "b", 0, ""),
    ];
    let mut found = Found::default();
    let paired = pairs(&receipts, &mut found);
    let ids: Vec<(i64, i64)> = paired
        .iter()
        .map(|p| (p.failed.row.id, p.next.row.id))
        .collect();
    assert_eq!(ids, [(2, 3), (3, 4)]);
    assert_eq!(paired[0].history.last_passed, Some(true));
    assert_eq!(paired[0].history.same_failure_on_these_files, 0);
    assert_eq!(paired[1].history.same_failure_on_these_files, 1);
}

#[test]
fn what_a_rule_settles_or_nobody_runs_again_is_counted_and_left_out() {
    let receipts = [
        receipt(1, "a", 1, "ModuleNotFoundError: No module named 'x'"),
        receipt(2, "a", 0, ""),
        receipt(3, "c", 1, LOCKED),
    ];
    let mut found = Found::default();
    assert!(pairs(&receipts, &mut found).is_empty());
    assert_eq!(found.funnel["left out: a rule settles it"], 1);
    assert_eq!(found.funnel["open: never run again"], 1);
}

#[test]
fn a_case_holds_nothing_that_was_known_only_after_the_decision() {
    let receipts = [receipt(2, "b", 1, LOCKED), receipt(4, "b", 0, "")];
    let mut found = Found::default();
    let paired = pairs(&receipts, &mut found);
    let settled = case(&paired[0], Action::Retry, None);
    assert_eq!(
        (settled.target.as_str(), settled.group.as_str()),
        ("retry", "fleet:run")
    );
    assert_eq!(settled.item, "receipt:2");
    assert!(settled.decided_at < settled.known_at);
    let same_failure_alone = History::of(&receipts[0].row, &[]);
    assert_eq!(
        settled.features,
        features(&state(&receipts[0].row, &same_failure_alone))
    );
    assert!(
        settled
            .ask
            .is_some_and(|ask| ask["questions"].get(NEXT_STEP).is_some())
    );
}

#[test]
fn a_scratch_folder_is_no_change_of_the_machine_unless_the_failure_names_it() {
    let failed = receipt(1, "a", 1, "FAIL mike launch::parser::tests::reads_commas");
    let next = receipt(2, "b", 0, "");
    let beside = between(&["src/launch/parser.rs"], &["mkdir -p /tmp/scratch"]);
    assert_eq!(
        settle(&failed, &next, &beside),
        Settled::Step(Action::FixCode)
    );
    let (locked, passes) = (receipt(1, "a", 1, LOCKED), receipt(2, "a", 0, ""));
    let made = between(&[], &["mkdir artifacts"]);
    assert_eq!(
        settle(&locked, &passes, &made),
        Settled::Step(Action::FixEnvironment)
    );
}

#[test]
fn a_test_that_passes_now_is_fixed_even_when_another_one_fails() {
    let mut failed = receipt(1, "a", 1, "FAIL mike launch::parser::tests::reads_commas");
    let next = receipt(2, "b", 1, "FAIL mike launch::writer::tests::writes");
    let edited = between(&["src/launch/parser.rs"], &[]);
    assert!(matches!(settle(&failed, &next, &edited), Settled::Open(_)));
    failed.row.command = "nextest run --no-fail-fast".into();
    assert_eq!(
        settle(&failed, &next, &edited),
        Settled::Step(Action::FixCode)
    );
}
