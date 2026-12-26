use super::assemble::{Found, session_discoveries};
use super::evidence::{SessionEvidence, Turn};
use super::steps::Step;
use super::test_steps::{
    accepted, at, bash, by_agent, edit, failing, lesson, session, turn, window,
};
use super::{Discovery, Signal};

const COMMAND: &str = "cargo nextest run -p app | tail -1";
const STALL: &str =
    "Command did not complete within its 20s timeout and was moved to the background (ID: b1).";

fn failed(request: i64) -> Step {
    bash(
        request,
        COMMAND,
        "Summary [ 1.0s] 9 tests run: 7 passed, 2 failed, 0 skipped",
    )
}

fn passed(request: i64) -> Step {
    bash(
        request,
        COMMAND,
        "Summary [ 1.0s] 9 tests run: 9 passed, 0 skipped",
    )
}

fn hard_recovery() -> Vec<Step> {
    vec![failed(1), failed(2), failed(3), edit(4), passed(5)]
}

fn read(evidence: &SessionEvidence) -> Found {
    session_discoveries(evidence, &window(0, 100))
}

fn kinds(found: &Found) -> Vec<&str> {
    found
        .discoveries
        .iter()
        .map(|found| found.kind.as_str())
        .collect()
}

fn observed(turn: Turn, change: i64, seen: i64) -> Turn {
    Turn {
        change_request_id: Some(change),
        observation_request_id: Some(seen),
        observation_use_id: Some(seen),
        observation_at: Some(at(seen)),
        ..turn
    }
}

#[test]
fn recovery_reports_ordered_evidence_and_what_the_tool_status_hid() {
    let found = read(&session(hard_recovery(), vec![turn(1, 1..=9)]));
    let [found] = found.discoveries.as_slice() else {
        panic!("expected one discovery");
    };
    assert_eq!(found.kind, "recovered_cargo_test");
    assert_eq!(found.signal, Signal::RecoveredCheck);
    assert_eq!(found.request_ids, [1, 2, 3, 4, 5]);
    assert_eq!((found.request_id, found.turn_id), (5, 1));
    assert_eq!((found.failed_runs, found.hidden_failures), (3, 3));
    assert_eq!((found.changes, found.passed), (1, Some(9)));
    assert_eq!(found.reaction, None);
}

#[test]
fn recovery_from_one_failure_in_one_turn_is_only_counted() {
    let steps = vec![failed(1), edit(2), passed(3)];
    let found = read(&session(steps, vec![turn(1, 1..=9)]));
    assert!(found.discoveries.is_empty());
    assert_eq!(found.quick_fixes, 1);
}

#[test]
fn recovery_across_turns_is_kept_with_the_turn_that_passed() {
    let pass = Step {
        turn_id: Some(2),
        ..passed(3)
    };
    let steps = vec![failed(1), edit(2), pass];
    let found = read(&session(steps, vec![turn(1, 1..=2), turn(2, 3..=9)]));
    assert_eq!(found.discoveries[0].turn_id, 2);
    assert_eq!(found.discoveries[0].turns, 2);
}

#[test]
fn unavailable_or_closed_parent_cannot_lend_its_verdict_to_a_recovery() {
    for (turn_id, worker, end) in [(Some(2), None, 9), (None, None, 9), (None, Some(8), 4)] {
        let steps = hard_recovery()
            .into_iter()
            .map(|step| Step {
                turn_id,
                agent_instance_id: worker,
                ..step
            })
            .collect();
        let evidence = session(steps, vec![accepted(turn(1, 1..=end), 9)]);
        assert!(read(&evidence).discoveries.is_empty());
    }
}

#[test]
fn recovery_with_a_lesson_saved_after_it_is_left_out() {
    let mut evidence = session(hard_recovery(), vec![turn(1, 1..=9)]);
    evidence.lessons = vec![lesson(3, 6, "anything")];
    let found = read(&evidence);
    assert!(found.discoveries.is_empty());
    assert_eq!(found.already_saved, 1);
}

#[test]
fn recovery_names_the_lesson_saved_while_the_check_still_failed() {
    let mut evidence = session(vec![failed(1), edit(3), passed(5)], vec![turn(1, 1..=9)]);
    evidence.lessons = vec![
        lesson(3, 2, "nextest cannot pass here"),
        lesson(4, 2, "keep titles short"),
    ];
    let found = read(&evidence);
    let earlier: Vec<i64> = found.discoveries[0]
        .earlier_lessons
        .iter()
        .map(|lesson| lesson.lesson_id)
        .collect();
    assert_eq!(earlier, [3]);
}

#[test]
fn recovery_belongs_to_the_window_in_which_its_result_arrived() {
    let evidence = session(hard_recovery(), vec![turn(1, 1..=9)]);
    let count = |start, end| {
        session_discoveries(&evidence, &window(start, end))
            .discoveries
            .len()
    };
    assert_eq!((count(0, 5), count(5, 9)), (0, 1));
}

#[test]
fn recovery_never_joins_the_steps_of_two_actors() {
    let mixed = vec![
        failed(1),
        failed(2),
        failed(3),
        by_agent(8, edit(4)),
        by_agent(8, passed(5)),
        passed(6),
    ];
    assert!(
        read(&session(mixed, vec![turn(1, 1..=9)]))
            .discoveries
            .is_empty()
    );
}

#[test]
fn recovery_of_each_worker_keeps_a_kind_of_its_own() {
    let steps = [8, 9]
        .into_iter()
        .flat_map(|agent| {
            hard_recovery().into_iter().map(move |step| Step {
                turn_id: None,
                ..by_agent(agent, step)
            })
        })
        .collect();
    let found = read(&session(steps, vec![turn(1, 1..=9)]));
    assert_eq!(
        kinds(&found),
        [
            "recovered_cargo_test/agent-8",
            "recovered_cargo_test/agent-9"
        ]
    );
    assert!(
        found
            .discoveries
            .iter()
            .all(|found| found.actor == "subagent" && found.turn_id == 1)
    );
}

#[test]
fn recovery_twice_in_a_turn_keeps_the_longer_one_and_counts_the_other() {
    let mut steps = hard_recovery();
    steps.extend([
        failed(6),
        failed(7),
        failed(8),
        edit(9),
        edit(10),
        passed(11),
    ]);
    let found = read(&session(steps, vec![turn(1, 1..=20)]));
    assert_eq!(found.discoveries.len(), 1);
    assert_eq!(found.discoveries[0].request_id, 11);
    assert_eq!(found.discoveries[0].more_in_turn, 1);
}

fn detour_steps() -> Vec<Step> {
    vec![
        bash(1, "take-picture http://box:80/message", STALL),
        bash(2, "bus-monitor http://box:80/message", "signal"),
        edit(3),
        bash(4, "curl http://box:80/state", "200"),
    ]
}

#[test]
fn other_route_needs_a_verified_turn_and_replaces_its_clean_success() {
    let plain = session(detour_steps(), vec![observed(turn(1, 1..=9), 3, 4)]);
    assert!(read(&plain).discoveries.is_empty());
    let told = session(
        detour_steps(),
        vec![observed(accepted(turn(1, 1..=9), 10), 3, 4)],
    );
    let found = read(&told);
    assert_eq!(kinds(&found), ["other_route"]);
    assert_eq!(found.discoveries[0].request_ids, [1, 2]);
}

#[test]
fn clean_success_waits_for_the_verdict_and_then_shows_change_and_observation() {
    let steps = vec![edit(3), bash(4, "curl http://box:80/state", "200")];
    let evidence = session(steps, vec![observed(accepted(turn(1, 1..=9), 30), 3, 4)]);
    let in_window = |start, end| session_discoveries(&evidence, &window(start, end)).discoveries;
    assert!(in_window(0, 20).is_empty());
    let found: Vec<Discovery> = in_window(20, 40);
    assert_eq!(found[0].signal, Signal::CleanSuccess);
    assert_eq!(found[0].request_ids, [3, 4]);
}

#[test]
fn clean_success_is_refused_when_corrected_or_when_the_observation_failed() {
    let seen = bash(4, "curl http://box:80/state", "200");
    let good = observed(accepted(turn(1, 1..=9), 10), 3, 4);
    let corrected = Turn {
        reaction: Some("corrected".to_owned()),
        ..good.clone()
    };
    for (steps, turn) in [
        (vec![edit(3), seen.clone()], corrected),
        (vec![edit(3), failing(seen)], good.clone()),
        (vec![edit(3), failed(4)], good),
    ] {
        assert!(read(&session(steps, vec![turn])).discoveries.is_empty());
    }
}
