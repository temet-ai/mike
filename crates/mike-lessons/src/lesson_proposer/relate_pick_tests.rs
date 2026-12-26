use chrono::{TimeZone, Utc};
use serde_json::json;

use super::*;
use crate::lesson_proposer::placement::Home;
use crate::lesson_proposer::placement_pick::{COVERED_KEY, PERSONA_KEY};
use crate::llm::decisions::Answer;

const RULE: &str = "a new rule";

fn neighbour(id: i64) -> NeighbourLesson {
    NeighbourLesson {
        id,
        text: format!("stored lesson {id}"),
        distance: 0.1,
        source: "operator".to_owned(),
        created_at: Utc.with_ymd_and_hms(2026, 11, 1, 0, 0, 0).unwrap(),
        source_turn_id: None,
        session_id: None,
    }
}

fn document(path: &str) -> GuidanceRow {
    GuidanceRow {
        reference: format!("ref:{path}"),
        source_name: "rules".to_owned(),
        relative_path: path.to_owned(),
        title: "A rule".to_owned(),
        body: String::new(),
        metadata: json!({}),
        similarity: None,
    }
}

fn pick(key: &str, p: f64) -> Answer {
    Answer::Choice {
        choice: key.to_owned(),
        probabilities: BTreeMap::from([(key.to_owned(), p)]),
        confidence: None,
    }
}

fn answered(relation: &str, p: f64, home: &str) -> Asked {
    Asked::answered(BTreeMap::from([
        (relation_key(1), pick(relation, p)),
        (HOME_KEY.to_owned(), pick(home, 0.8)),
        (
            PERSONA_KEY.to_owned(),
            Answer::Noul {
                noul: 0.1,
                confidence: None,
            },
        ),
    ]))
}

#[test]
fn compose_update_relation_asks_for_replacement_text() -> anyhow::Result<()> {
    let answer = compose(
        &answered("update", 0.9, "memory"),
        RULE,
        &[neighbour(1)],
        &[],
    )
    .ok_or_else(|| anyhow::anyhow!("expected an answer"))?;
    assert_eq!(answer.decisions[0].decision, Relation::Update);
    assert!(needs_replacement(&answer));
    assert_eq!(answer.placement.map(|p| p.home), Some(Home::Memory));
    Ok(())
}

#[test]
fn compose_unsure_skip_becomes_update_when_the_new_text_holds_all_of_the_stored_one()
-> anyhow::Result<()> {
    let answer = compose(&answered("skip", 0.4, "memory"), RULE, &[neighbour(1)], &[])
        .ok_or_else(|| anyhow::anyhow!("expected an answer"))?;
    assert_eq!(answer.decisions[0].decision, Relation::Update);
    Ok(())
}

#[test]
fn compose_confident_skip_stays_skip_without_replacement() -> anyhow::Result<()> {
    let answer = compose(&answered("skip", 0.9, "memory"), RULE, &[neighbour(1)], &[])
        .ok_or_else(|| anyhow::anyhow!("expected an answer"))?;
    assert_eq!(answer.decisions[0].decision, Relation::Skip);
    assert!(!needs_replacement(&answer));
    Ok(())
}

#[test]
fn compose_failed_or_missing_answers_give_the_model_path() {
    assert!(compose(&Asked::failed_with("timeout"), RULE, &[neighbour(1)], &[]).is_none());
    let partial = Asked::answered(BTreeMap::from([(HOME_KEY.to_owned(), pick("memory", 0.9))]));
    assert!(compose(&partial, RULE, &[neighbour(1)], &[]).is_none());
}

#[test]
fn placement_from_keeps_only_a_shown_document_and_the_persona_flag() -> anyhow::Result<()> {
    let shown = vec![document("rules/deploy.md")];
    let asked = Asked::answered(BTreeMap::from([
        (HOME_KEY.to_owned(), pick("nowhere", 0.9)),
        (COVERED_KEY.to_owned(), pick("rules/deploy.md", 0.8)),
        (
            PERSONA_KEY.to_owned(),
            Answer::Noul {
                noul: 0.9,
                confidence: None,
            },
        ),
    ]));
    let placement =
        placement_from(&asked, &shown).ok_or_else(|| anyhow::anyhow!("expected a placement"))?;
    assert_eq!(placement.home, Home::Nowhere);
    assert_eq!(placement.covered_by, "rules/deploy.md");
    assert!(placement.persona);
    Ok(())
}

#[test]
fn jev_without_an_environment_is_absent_so_the_model_path_runs() {
    assert!(Jev::new(None).is_none());
}

#[test]
fn questions_cover_every_neighbour_the_home_and_the_documents() {
    let shown = vec![document("rules/deploy.md")];
    let asked = questions(&[neighbour(1), neighbour(2)], &shown);
    for key in ["relation_1", "relation_2", "home", "persona", "covered_by"] {
        assert!(asked.contains_key(key), "missing {key}");
    }
    let value = state("new rule", &[neighbour(1)], &shown);
    assert_eq!(value["stored_lessons"][0]["lesson_id"], 1);
    assert_eq!(value["shown_documents"][0]["path"], "rules/deploy.md");
}

#[test]
fn document_cards_carry_the_frontmatter_summary() {
    let mut doc = document("rules/deploy.md");
    doc.metadata = json!({ "summary": "Deploys go through scripts/deploy-proxy.sh only." });
    doc.body = "---\nsummary: x\n---\nbody text".to_owned();
    let value = state("new rule", &[], &[doc]);
    assert_eq!(
        value["shown_documents"][0]["summary"],
        "Deploys go through scripts/deploy-proxy.sh only."
    );
}

#[test]
fn document_cards_fall_back_to_the_first_300_chars_after_the_frontmatter() {
    let mut doc = document("rules/deploy.md");
    doc.body = format!("---\ntitle: T\npaths: a\n---\n\n{}", "w".repeat(500));
    let value = state("new rule", &[], &[doc]);
    assert_eq!(value["shown_documents"][0]["summary"], "w".repeat(300));
    let mut plain = document("rules/other.md");
    plain.body = "no frontmatter here".to_owned();
    let value = state("new rule", &[], &[plain]);
    assert_eq!(
        value["shown_documents"][0]["summary"],
        "no frontmatter here"
    );
}

#[test]
fn sure_enough_keeps_a_lesson_whose_command_the_stored_one_lacks() {
    let stored = "Deploy with the script.";
    let rule = "Deploy with `scripts/deploy-everywhere <sha>`.";
    assert_eq!(
        sure_enough(Relation::Skip, 0.95, rule, stored),
        Relation::Update
    );
    let both = "Deploy with `scripts/deploy-proxy.sh`.";
    assert_eq!(
        sure_enough(Relation::Skip, 0.95, rule, both),
        Relation::Store
    );
    assert_eq!(
        sure_enough(Relation::Skip, 0.95, stored, stored),
        Relation::Skip
    );
}

#[test]
fn sure_enough_stores_beside_the_old_lesson_when_a_replacement_is_a_guess() {
    assert_eq!(
        sure_enough(Relation::Update, 0.55, "a", "b"),
        Relation::Store
    );
    assert_eq!(
        sure_enough(Relation::Merge, 0.59, "a", "b"),
        Relation::Store
    );
    assert_eq!(
        sure_enough(Relation::Update, 0.6, "a", "b"),
        Relation::Update
    );
    assert_eq!(
        sure_enough(Relation::Contradicts, 0.4, "a", "b"),
        Relation::Contradicts
    );
}

#[test]
fn repeated_word_for_word_is_skipped_without_a_question() {
    let stored = [neighbour(1), neighbour(2)];
    let decisions = repeated_lesson("Stored lesson 2.", &stored)
        .map(|(answer, _)| answer.decisions)
        .unwrap_or_default();
    assert_eq!(
        decisions
            .iter()
            .map(|d| (d.lesson_id, d.decision))
            .collect::<Vec<_>>(),
        [(2, Relation::Skip)]
    );
    assert!(repeated_lesson("another rule", &[neighbour(1)]).is_none());
}
