use std::collections::BTreeMap;

use chrono::Utc;

use super::*;
use crate::llm::decisions::Answer;
use crate::store::persistence::lessons::write_time::PlannedRelation;

fn neighbour(id: i64, text: &str) -> NeighbourLesson {
    NeighbourLesson {
        id,
        text: text.to_owned(),
        distance: 0.25,
        source: "operator".to_owned(),
        created_at: Utc::now(),
        source_turn_id: None,
        session_id: None,
    }
}

fn document(path: &str, body: &str) -> GuidanceRow {
    GuidanceRow {
        reference: format!("ref:{path}"),
        source_name: "rules".to_owned(),
        relative_path: path.to_owned(),
        title: "A rule".to_owned(),
        body: body.to_owned(),
        metadata: json!({}),
        similarity: None,
    }
}

#[test]
fn neighbour_items_name_the_proposal_and_the_stored_lesson() {
    let made = neighbour_items(
        "proposal:verdict:9",
        "Run `scripts/cx`.",
        &[neighbour(4, "Run it.")],
    );
    assert_eq!(made[0].question_key, "relation_4");
    assert_eq!(made[0].item_key, "proposal:verdict:9/lesson:4");
    assert_eq!(made[0].features["closeness"], json!(0.75));
    assert_eq!(made[0].features["details_only_newer"], json!(1.0));
}

#[test]
fn placement_items_ask_about_a_document_only_when_one_was_shown() {
    let without = placement_items("lesson:1/rev:2", Some(2), "Deploy with the script.", &[]);
    assert_eq!(without.len(), 2);
    let shown = [document("rules/deploy.md", "Deploy with the script only.")];
    let with = placement_items("lesson:1/rev:2", Some(2), "Deploy with the script.", &shown);
    assert_eq!(with[2].question_key, COVERED_KEY);
    assert!(
        with[2].features.is_empty(),
        "a path holds a slash, which an option name may not"
    );
}

fn pick(code: &str) -> Answer {
    Answer::Choice {
        choice: code.to_owned(),
        probabilities: BTreeMap::new(),
        confidence: Some(0.9),
    }
}

fn decided(found: &[(i64, Relation)]) -> RelateAnswer {
    RelateAnswer {
        decisions: found
            .iter()
            .map(|(lesson_id, decision)| CandidateDecision {
                lesson_id: *lesson_id,
                decision: *decision,
                reason: String::new(),
            })
            .collect(),
        replacement: String::new(),
        placement: None,
        attempt_id: None,
    }
}

fn linked(lesson_id: i64, kind: &str, evidence: Value) -> PlannedRelation {
    PlannedRelation {
        to_lesson_id: lesson_id,
        kind: kind.to_owned(),
        distance: 0.2,
        rationale: String::new(),
        evidence,
    }
}

fn done(effects: &[ItemEffect]) -> Vec<(&str, Option<Value>, Option<&str>)> {
    effects
        .iter()
        .map(|e| {
            (
                e.action.as_str(),
                e.effective.clone(),
                e.overridden_by.as_deref(),
            )
        })
        .collect()
}

#[test]
fn effects_when_the_answer_was_not_followed_name_what_was_done_instead() {
    let asked = Asked::answered(BTreeMap::from([
        ("relation_4".to_owned(), pick("skip")),
        ("relation_5".to_owned(), pick("update")),
        ("relation_6".to_owned(), pick("update")),
        ("relation_7".to_owned(), pick("merge")),
    ]));
    let answer = decided(&[
        (4, Relation::Store),
        (5, Relation::Update),
        (6, Relation::Update),
        (7, Relation::Merge),
    ]);
    let verdict = WriteTimeVerdict {
        relations: vec![
            linked(5, "supersedes", json!({})),
            linked(6, "supersedes", json!({ WOULD_LOSE: ["scripts/cx"] })),
        ],
        ..WriteTimeVerdict::store()
    };
    assert_eq!(
        done(&effects(&asked, &answer, &verdict, "proposal:verdict:9")),
        [
            (NOTHING_DONE, Some(json!("store")), Some(NOT_SAFE)),
            ("update", Some(json!("update")), None),
            (LINKED_ONLY, Some(json!("update")), Some(NOT_SAFE)),
            (NOTHING_DONE, Some(json!("store")), Some(NO_REPLACEMENT)),
        ]
    );
}

#[test]
fn effects_of_a_skipped_proposal_act_on_the_repeated_lesson_alone() {
    let asked = Asked::answered(BTreeMap::from([
        ("relation_4".to_owned(), pick("skip")),
        ("relation_5".to_owned(), pick("update")),
        (HOME_KEY.to_owned(), pick("rule")),
    ]));
    let answer = decided(&[(4, Relation::Skip), (5, Relation::Update)]);
    let verdict = WriteTimeVerdict {
        action: WriteAction::Skip { target: 4 },
        ..WriteTimeVerdict::store()
    };
    assert_eq!(
        done(&effects(&asked, &answer, &verdict, "proposal:verdict:9")),
        [
            ("skip", Some(json!("skip")), None),
            (NOTHING_DONE, None, Some(SKIPPED_FOR_ANOTHER)),
            (NOTHING_DONE, None, Some(NOT_PLACED_THERE)),
        ]
    );
}

#[test]
fn placement_effects_give_the_home_the_lesson_got_and_not_the_one_answered() {
    let asked = Asked::answered(BTreeMap::from([
        (HOME_KEY.to_owned(), pick("agent")),
        (COVERED_KEY.to_owned(), pick(NO_DOCUMENT)),
        (
            PERSONA_KEY.to_owned(),
            Answer::Noul {
                noul: 0.2,
                confidence: None,
            },
        ),
    ]));
    let placed = Placement::memory("not a persona");
    assert_eq!(
        done(&placement_effects(&asked, Some(&placed), "lesson:4")),
        [
            ("memory", Some(json!("memory")), Some(NOT_PLACED_THERE)),
            (NO_DOCUMENT, Some(json!(NO_DOCUMENT)), None),
            ("memory", Some(json!(false)), None),
        ]
    );
}
