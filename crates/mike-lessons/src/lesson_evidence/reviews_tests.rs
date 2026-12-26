use chrono::Duration;

use super::*;

fn lesson(placement: Option<&str>, proposal: Option<&str>) -> LessonSubject {
    LessonSubject {
        id: 7,
        revision: 2,
        project_id: Some(1),
        topic: Some("deploys".to_owned()),
        audience: Some("any".to_owned()),
        placement: placement.map(str::to_owned),
        covered_by: None,
        archived: None,
        duplicate_of: Some(4),
        created_at: Utc::now(),
        proposal: proposal.map(str::to_owned),
    }
}

fn brief(seen: &[Observation]) -> Vec<(&str, &str, Seen, Option<&str>)> {
    seen.iter()
        .map(|o| {
            (
                o.point.as_str(),
                o.item_key.as_str(),
                o.state,
                o.value.as_deref(),
            )
        })
        .collect()
}

#[test]
fn placement_accepted_settles_the_home_and_declined_only_rules_it_out() {
    let lesson = lesson(Some("rule"), Some("proposal:verdict:3"));
    let accepted = of_placement(&lesson, PlacementDecision::Accepted, None);
    assert_eq!(
        brief(&accepted),
        [
            (
                "lesson_relate",
                "lesson:7/rev:2",
                Seen::Settled,
                Some("rule")
            ),
            (
                "lesson_relate",
                "proposal:verdict:3",
                Seen::Settled,
                Some("rule")
            )
        ]
    );
    let declined = of_placement(&lesson, PlacementDecision::Declined, None);
    assert!(declined.iter().all(|o| o.state == Seen::Excluded));
    for reason in ["wording", "not_useful", "duplicate"] {
        let said = of_placement(&lesson, PlacementDecision::Declined, Some(reason));
        assert!(said.is_empty(), "{reason} says nothing about the home");
    }
}

#[test]
fn an_author_settles_the_topic_and_the_replacement_they_named() {
    let seen = of_author(&lesson(None, None), Some("deploys"), Some(5));
    assert_eq!(
        brief(&seen),
        [
            (
                "topic_assign",
                "lesson:7/rev:2",
                Seen::Settled,
                Some("deploys")
            ),
            (
                "lesson_relation",
                "pair:7/5",
                Seen::Settled,
                Some("supersedes")
            )
        ]
    );
    assert!(seen.iter().all(|o| o.writer == SESSION && !o.assisted));
    assert!(of_author(&lesson(None, None), None, None).is_empty());
}

fn relation(method: &str) -> LessonRelationRow {
    let now = Utc::now();
    LessonRelationRow {
        id: 11,
        uuid: uuid::Uuid::nil(),
        from_lesson_id: 7,
        from_lesson_text: String::new(),
        from_lesson_created_at: now,
        to_lesson_id: 5,
        to_lesson_text: String::new(),
        to_lesson_created_at: now - Duration::days(2),
        kind: "refines".to_owned(),
        method: method.to_owned(),
        status: "proposed".to_owned(),
        candidate_distance: None,
        evidence_json: json!({}),
        proposer_model: None,
        proposer_rationale: None,
        adjudicator_model: None,
        adjudicator_agrees: None,
        adjudicator_rationale: None,
        detector_version: String::new(),
        proposed_at: now,
        decided_at: None,
        decided_by: None,
        created_at: now,
    }
}

#[test]
fn a_rejected_relation_rules_its_kind_out_unless_the_right_one_is_named() {
    let row = relation("adjudicated");
    let value = |seen: Vec<Observation>| (seen[0].state, seen[0].value.clone());
    assert_eq!(
        value(of_relation(&row, false, None)),
        (Seen::Excluded, Some("refines".to_owned()))
    );
    assert_eq!(
        value(of_relation(&row, false, Some("unrelated"))),
        (Seen::Settled, Some("unrelated".to_owned()))
    );
    assert_eq!(of_relation(&row, true, None)[0].item_key, "pair:7/5");
    assert_eq!(
        of_relation(&relation("artifact_reference"), true, None).len(),
        2
    );
}

#[test]
fn restoring_a_skipped_proposal_says_only_that_it_was_no_repeat() {
    let lesson = lesson(None, Some("proposal:verdict:3"));
    let restored = |archived: &'static str| of_review(&lesson, LessonReview::Restored { archived });
    assert_eq!(
        brief(&restored("duplicate")),
        [(
            "lesson_relate",
            "proposal:verdict:3/lesson:4",
            Seen::Excluded,
            Some("skip")
        )]
    );
    assert_eq!(restored("covered")[0].value.as_deref(), Some("nowhere"));
    assert_eq!(
        brief(&restored("not_a_lesson")),
        [(
            "lesson_shape",
            "lesson:7/rev:2",
            Seen::Settled,
            Some("true")
        )]
    );
    assert!(restored("trimmed").is_empty());
}

#[test]
fn filing_by_hand_settles_only_what_was_set() {
    let seen = of_filing(&lesson(None, None), Some("tests"), None);
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].source, OPERATOR_TOPIC);
    assert_eq!(seen[0].detail["was"], "deploys");
    let seen = of_filing(&lesson(None, None), None, Some("operator"));
    assert_eq!(seen[0].point, "lesson_audience");
}
