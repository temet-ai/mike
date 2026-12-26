use super::*;
use crate::lesson_cache::{InjectableLesson, LessonAudience, LessonRoute, SessionAudience};

const FINISH_THE_WORK: &str = "Treat a task as finished only when the change is pushed, merged and deployed, and any linked issue is closed. Don't stop at a local commit.";
const TEST_DATABASE: &str = "Keep test runs out of the real mike capture database.";

fn rules(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| (*text).to_owned()).collect()
}

fn lesson(text: &str, audience: LessonAudience) -> InjectableLesson {
    InjectableLesson {
        id: 1,
        kind: "preference".to_owned(),
        text: text.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: Some(audience),
        situational: false,
    }
}

#[test]
fn the_steps_a_runs_rules_forbid_are_read_from_their_sentences() {
    let run = rules(&[
        "No session opens a pull request, deploys, closes or comments on an issue, or switches the branch of this checkout.",
        "Commit titles are `type(N): description` with the issue's own title. No Claude attribution in a commit.",
    ]);
    assert_eq!(
        forbidden_by(&run),
        [
            DeliveryStep::PullRequest,
            DeliveryStep::Deploy,
            DeliveryStep::CloseIssue
        ]
    );
    assert_eq!(
        forbidden_by(&rules(&["Seats don't push; merge main before a report."])),
        [DeliveryStep::Push],
        "a step is forbidden only in the sentence that forbids it"
    );
    assert_eq!(
        forbidden_by(&rules(&["Deploy to staging, never by hand."])),
        [],
        "a step named before the forbidding word is not what it forbids"
    );
    assert_eq!(forbidden_by(&[]), []);
}

#[test]
fn a_fleet_seat_gets_a_lesson_for_any_session_unless_its_run_forbids_the_step() {
    let ruled = SessionAudience::FleetSeat {
        ruled: vec![DeliveryStep::Deploy],
    };
    let free = SessionAudience::FleetSeat { ruled: Vec::new() };
    let finish = lesson(FINISH_THE_WORK, LessonAudience::Any);
    assert!(!ruled.admits(&finish));
    assert!(free.admits(&finish));
    assert!(ruled.admits(&lesson(TEST_DATABASE, LessonAudience::Any)));
    assert!(!free.admits(&lesson(TEST_DATABASE, LessonAudience::Operator)));
}

#[test]
fn a_file_name_does_not_name_a_step() {
    for text in [
        "Look for a repeated timeout in `.deploy/mike.log` first.",
        "Read scripts/deploy-proxy.sh, then merge-check.py.",
    ] {
        assert!(!DeliveryStep::Deploy.is_named_in(text), "{text}");
        assert!(!DeliveryStep::Merge.is_named_in(text), "{text}");
    }
    assert!(DeliveryStep::Deploy.is_named_in("Merge it, then deploy."));
}

#[test]
fn a_seat_gets_no_topic_named_after_a_step_its_run_forbids() {
    let seat = SessionAudience::FleetSeat {
        ruled: vec![DeliveryStep::Deploy, DeliveryStep::PullRequest],
    };
    for (topic, admitted) in [
        ("deploy", false),
        ("mac-deploys", false),
        ("pull-requests", false),
        ("mike-db-tests", true),
        ("merging", true),
    ] {
        assert_eq!(seat.admits_topic(topic), admitted, "{topic}");
        assert!(SessionAudience::Operator.admits_topic(topic));
    }
}
