use serde_json::{Value, json};
use uuid::Uuid;

use super::asking::{CONSUMER, FEATURES, spawn_draws};
use super::decided::{self, Decided};
use super::questions::{key, questions};
use super::{Candidate, POINT, POLICY, in_time};
use crate::lesson_cache::assignment::{Assignment, assign};
use crate::lesson_cache::{DrawStage, LeftAt};
use crate::lesson_delivery::considered::ConsideredRow;
use crate::llm::decisions::Answer;
use crate::llm::decisions::asked_for;
use crate::llm::decisions::point::{Asked, Decider};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::{ByFit, ByRule, ItemEffect, LEARNING, Trace};
use crate::session_state::actors::{self, Decision};
use crate::state::AppState;
use crate::store::persistence::lesson_injections::draws::DrawRow;

const MATCH_FLOOR: &str = "match_floor";

pub fn commit(state: &AppState, session: &str, rows: &[ConsideredRow]) {
    commit_with(state.decider(POINT), session, rows);
}

pub(super) fn commit_with(decider: Option<Decider>, session: &str, rows: &[ConsideredRow]) {
    if rows.is_empty() {
        return;
    }
    let context_id = decided::context_of(session);
    let mut sent = by_the_model(session, context_id, rows);
    let acting = decider.and_then(|decider| {
        let session_id = super::session_db_id(&decider, session)?;
        let decision = actors::decide_cached(Some(decider.persist()), &POLICY, session_id);
        (decision == Decision::Act).then_some((decider, session_id))
    });
    if let Some((decider, session_id)) = acting {
        let settling = Settling {
            session_id,
            decider,
            session,
            context_id,
        };
        sent.extend(settling.by_the_fit(rows));
        sent.extend(settling.by_the_match(rows));
    }
    assign(session, &sent);
}

fn by_the_model(session: &str, context_id: i64, rows: &[ConsideredRow]) -> Vec<(i64, Assignment)> {
    rows.iter()
        .filter(|row| row.left_at == LeftAt::Chosen && !row.is_kept_by_the_fit())
        .filter_map(|row| {
            let found = decided::found_in(session, context_id, row.lesson_id, None)?;
            let assignment = found
                .assignment
                .filter(|_| found.decision == Decided::Sent)?;
            Some((row.lesson_id, assignment))
        })
        .collect()
}

struct Settling<'a> {
    decider: Decider,
    session: &'a str,
    session_id: i64,
    context_id: i64,
}

impl Settling<'_> {
    fn by_the_fit(&self, rows: &[ConsideredRow]) -> Vec<(i64, Assignment)> {
        let decided: Vec<&ConsideredRow> = rows
            .iter()
            .filter(|row| {
                let kept = row.is_kept_by_the_fit()
                    && decided::is_kept_by_a_fit(self.session, self.context_id, row.lesson_id);
                row.is_held_by_the_fit() || kept
            })
            .collect();
        let Some(fit) = decided.iter().find_map(|row| Some(row.selection?.fit)) else {
            return Vec::new();
        };
        let answers = decided
            .iter()
            .filter_map(|row| {
                let noul = row.selection?.applicable;
                let answer = Answer::Noul {
                    noul,
                    confidence: None,
                };
                Some((key(row.lesson_id), answer))
            })
            .collect();
        let asked = self.decider.settled_by_fit(
            FEATURES,
            &facts(&decided),
            &questions(&candidates(&decided)),
            &self.subject(),
            ByFit {
                artifact_id: None,
                digest: format!("lesson_selection:{fit}"),
                answers,
            },
        );
        self.settled(asked, &decided)
    }

    fn by_the_match(&self, rows: &[ConsideredRow]) -> Vec<(i64, Assignment)> {
        let enrolled: Vec<&ConsideredRow> = rows
            .iter()
            .filter(|row| row.draw.is_some_and(|draw| draw.stage == DrawStage::Match))
            .collect();
        if enrolled.is_empty() {
            return Vec::new();
        }
        let answers = enrolled
            .iter()
            .map(|row| {
                let answer = Answer::Noul {
                    noul: 0.0,
                    confidence: None,
                };
                (key(row.lesson_id), answer)
            })
            .collect();
        let asked = self.decider.settled_by_rule(
            FEATURES,
            &facts(&enrolled),
            &questions(&candidates(&enrolled)),
            &self.subject(),
            ByRule {
                rule: MATCH_FLOOR,
                answers,
            },
        );
        self.settled(asked, &enrolled)
    }

    fn subject(&self) -> DecisionSubject {
        DecisionSubject {
            session_id: Some(self.session_id),
            trace: Trace {
                subject_key: Some(format!(
                    "prompt:{}",
                    in_time::prompt_id().unwrap_or_else(Uuid::new_v4)
                )),
                feature_version: Some(FEATURES.to_owned()),
                ..Trace::default()
            },
            ..DecisionSubject::default()
        }
    }

    fn settled(&self, asked: Asked, rows: &[&ConsideredRow]) -> Vec<(i64, Assignment)> {
        let Some(attempt) = asked.attempt_id else {
            return Vec::new();
        };
        asked_for::asked(self.decider.persist(), Some(attempt));
        spawn_draws(&self.decider, self.draws(attempt, rows));
        let effects: Vec<ItemEffect> = rows.iter().map(|row| effect(row)).collect();
        let composed = json!({ "verdict": { "decided_by": "lesson_selection" } });
        let applied = if rows.iter().any(|row| goes_out(row)) {
            "sent"
        } else {
            "held"
        };
        let decider = self.decider.clone();
        tokio::spawn(async move {
            decider
                .mark_items(&asked, composed, applied, &effects)
                .await;
        });
        rows.iter()
            .filter(|row| goes_out(row))
            .map(|row| {
                let chance = row.draw.map_or(1.0, |draw| draw.chance);
                (row.lesson_id, Assignment { attempt, chance })
            })
            .collect()
    }

    fn draws(&self, attempt_id: Uuid, rows: &[&ConsideredRow]) -> Vec<DrawRow> {
        rows.iter()
            .filter_map(|row| {
                let draw = row.draw?;
                Some(DrawRow {
                    attempt_id,
                    lesson_id: row.lesson_id,
                    session_id: self.session_id,
                    lesson_revision: Some(row.revision),
                    context_id: self.context_id,
                    stage: draw.stage.code(),
                    chance: draw.chance,
                    drawn: draw.drawn,
                })
            })
            .collect()
    }
}

fn goes_out(row: &ConsideredRow) -> bool {
    row.is_drawn() || row.is_kept_by_the_fit()
}

fn effect(row: &ConsideredRow) -> ItemEffect {
    let action = if goes_out(row) { "sent" } else { "held" };
    let mut effect = ItemEffect::new(key(row.lesson_id), CONSUMER, action);
    effect.chance = row.draw.map(|draw| draw.chance);
    effect.overridden_by = row.is_drawn().then(|| "let_through".to_owned());
    effect
}

fn candidates(rows: &[&ConsideredRow]) -> Vec<Candidate<'static>> {
    rows.iter()
        .map(|row| Candidate {
            id: row.lesson_id,
            kind: "",
            text: "",
            situational: false,
            topic_line: false,
        })
        .collect()
}

fn facts(rows: &[&ConsideredRow]) -> Value {
    let lessons: serde_json::Map<String, Value> = rows
        .iter()
        .map(|row| {
            let facts = json!({ "revision": row.revision, "match": row.score });
            (row.lesson_id.to_string(), facts)
        })
        .collect();
    let seen: serde_json::Map<String, Value> = rows
        .iter()
        .filter_map(|row| Some((key(row.lesson_id), row.inputs?.flat())))
        .collect();
    json!({ "lessons": lessons, LEARNING: seen })
}

#[cfg(test)]
#[path = "commit_tests.rs"]
mod tests;
