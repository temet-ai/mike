use super::{Decided, decide};
use crate::lesson_proposer::relate::{WriteAction, WriteTimeVerdict};
use crate::store::persistence::lessons::write_time::PlannedRelation;

fn relation(kind: &str, to_lesson_id: i64) -> PlannedRelation {
    PlannedRelation {
        to_lesson_id,
        kind: kind.to_owned(),
        distance: 0.1,
        rationale: "the same step".to_owned(),
        evidence: serde_json::json!({}),
    }
}

fn verdict(action: WriteAction, relations: Vec<PlannedRelation>) -> WriteTimeVerdict {
    WriteTimeVerdict {
        action,
        relations,
        ..WriteTimeVerdict::store()
    }
}

fn replacing(kind: &str) -> WriteTimeVerdict {
    let action = WriteAction::Replace {
        replacement: "Update the guide with the page.".to_owned(),
    };
    verdict(action, vec![relation("contradicts", 3), relation(kind, 7)])
}

#[test]
fn decide_alone_and_like_nothing_waits() {
    assert_eq!(decide(WriteTimeVerdict::store(), false), Decided::Wait);
}

#[test]
fn decide_repeated_in_another_session_writes_the_verdict_unchanged() {
    for told in [WriteTimeVerdict::store(), replacing("supersedes")] {
        assert_eq!(decide(told.clone(), true), Decided::Write(told));
    }
}

#[test]
fn decide_alone_and_already_said_is_written_as_evidence() {
    let skip = verdict(WriteAction::Skip { target: 7 }, vec![relation("recurs", 7)]);
    let discard = verdict(
        WriteAction::Discard {
            covered_by: "AGENTS.md".to_owned(),
        },
        Vec::new(),
    );
    for told in [skip, discard] {
        assert_eq!(decide(told.clone(), false), Decided::Write(told));
    }
}

#[test]
fn decide_alone_never_rewrites_the_lesson_it_matches() {
    for kind in ["supersedes", "refines"] {
        let expected = verdict(WriteAction::Skip { target: 7 }, vec![relation("recurs", 7)]);
        assert_eq!(decide(replacing(kind), false), Decided::Write(expected));
    }
}
