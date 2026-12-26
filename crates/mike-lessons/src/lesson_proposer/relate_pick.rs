use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use super::placement::{self, LessonToPlace, PlacementAnswer};
use super::placement_pick::{
    HOME_KEY, MIN_PERSONA, document_cards, placement_from, placement_questions,
};
use super::relate::{CandidateDecision, RelateAnswer, Relation, WriteTimeVerdict};
use super::relate_items::{effects, neighbour_items, placement_effects, placement_items, sources};
use crate::lesson_evidence::asking::{Item, about, with_features};
use crate::lesson_evidence::keys;
use crate::lesson_evidence::pair::same_text;
use crate::lesson_evidence::text::instructions_missing_from;
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::trace::{ByRule, ItemEffect};
use crate::llm::decisions::{Answer, Question, record::DecisionSubject};
use crate::store::persistence::lessons::write_time::NeighbourLesson;
use crate::store::persistence::project_knowledge::GuidanceRow;

pub const POINT: &str = "lesson_relate";
pub const RELATE_SET: &str = "lesson_relate_v1";
pub const PLACE_SET: &str = "lesson_relate_placement_v2";
pub const MIN_SKIP: f64 = 0.6;
pub const MIN_REPLACE: f64 = 0.6;
pub const LESSON_CHARS: usize = 700;

pub struct Jev {
    decider: Decider,
    tripped: AtomicBool,
}

impl Jev {
    pub fn new(env: Option<&DecisionEnv>) -> Option<Self> {
        Some(Self {
            decider: env?.decider(POINT)?,
            tripped: AtomicBool::new(false),
        })
    }

    pub fn is_tripped(&self) -> bool {
        self.tripped.load(Ordering::Relaxed)
    }

    pub fn trip(&self) {
        self.tripped.store(true, Ordering::Relaxed);
    }

    pub fn decider(&self) -> &Decider {
        &self.decider
    }
}

pub fn relation_key(id: i64) -> String {
    format!("relation_{id}")
}

pub fn relation_from(code: &str) -> Option<Relation> {
    match code {
        "store" => Some(Relation::Store),
        "skip" => Some(Relation::Skip),
        "update" => Some(Relation::Update),
        "merge" => Some(Relation::Merge),
        "contradicts" => Some(Relation::Contradicts),
        _ => None,
    }
}

const RELATIONS: &[(&str, &str)] = &[
    ("store", "unrelated, or similar only in topic; both stay"),
    (
        "skip",
        "the stored lesson already says everything the new one says, with no condition, command, path or value missing",
    ),
    (
        "update",
        "same subject, and the new lesson corrects, replaces or restates the stored one so the new text should win",
    ),
    (
        "merge",
        "complementary parts of one rule, which one lesson should replace both",
    ),
    (
        "contradicts",
        "the two cannot both be true and neither is simply the newer version of the other",
    ),
];

pub fn questions(
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
) -> BTreeMap<String, Question> {
    let mut out = placement_questions(shown);
    for n in neighbours {
        out.insert(
            relation_key(n.id),
            choice(
                &format!(
                    "How does the new lesson relate to stored lesson {}? Near-duplicates in wording can be opposites: \"X is broken\" and \"X was fixed\" are an update or contradicts, never skip.",
                    n.id
                ),
                RELATIONS,
            ),
        );
    }
    out
}

pub fn state(rule: &str, neighbours: &[NeighbourLesson], shown: &[GuidanceRow]) -> Value {
    json!({
        "new_lesson": head_chars(rule.trim(), LESSON_CHARS),
        "stored_lessons": neighbours
            .iter()
            .map(|n| json!({
                "lesson_id": n.id,
                "text": head_chars(&n.text, LESSON_CHARS),
                "similarity": (f64::from(1.0 - n.distance) * 100.0).round() / 100.0,
                "source": n.source,
                "recorded": n.created_at.format("%Y-%m-%d").to_string(),
            }))
            .collect::<Vec<_>>(),
        "shown_documents": document_cards(shown),
    })
}

pub fn sure_enough(chosen: Relation, p: f64, rule: &str, stored: &str) -> Relation {
    let adds_nothing = instructions_missing_from(rule, stored).is_empty();
    let covers_the_stored = instructions_missing_from(stored, rule).is_empty();
    match chosen {
        Relation::Skip if p >= MIN_SKIP && adds_nothing => Relation::Skip,
        Relation::Skip if covers_the_stored => Relation::Update,
        Relation::Skip => Relation::Store,
        Relation::Update | Relation::Merge if p < MIN_REPLACE => Relation::Store,
        other => other,
    }
}

fn decision_for(asked: &Asked, rule: &str, n: &NeighbourLesson) -> Option<CandidateDecision> {
    let (code, p) = asked.choice(&relation_key(n.id))?;
    let chosen = relation_from(code)?;
    let decision = sure_enough(chosen, p, rule, &n.text);
    let mut reason = format!("The decision model chose {code} (probability {p:.2})");
    if decision != chosen {
        reason.push_str(&format!(
            "; {} instead, because that would lose guidance or was not sure enough",
            decision.code()
        ));
    }
    Some(CandidateDecision {
        lesson_id: n.id,
        decision,
        reason,
    })
}

pub fn repeated_lesson<'a>(
    rule: &str,
    neighbours: &'a [NeighbourLesson],
) -> Option<(RelateAnswer, &'a NeighbourLesson)> {
    let twin = neighbours.iter().find(|n| same_text(rule, &n.text))?;
    let answer = RelateAnswer {
        decisions: vec![CandidateDecision {
            lesson_id: twin.id,
            decision: Relation::Skip,
            reason: format!("Lesson {} has the same words", twin.id),
        }],
        replacement: String::new(),
        placement: None,
        attempt_id: None,
    };
    Some((answer, twin))
}

pub fn compose(
    asked: &Asked,
    rule: &str,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
) -> Option<RelateAnswer> {
    if asked.failed() {
        return None;
    }
    let decisions: Option<Vec<CandidateDecision>> = neighbours
        .iter()
        .map(|n| decision_for(asked, rule, n))
        .collect();
    Some(RelateAnswer {
        decisions: decisions?,
        replacement: String::new(),
        placement: Some(placement_from(asked, shown)?),
        attempt_id: asked.attempt_id,
    })
}

pub fn needs_replacement(answer: &RelateAnswer) -> bool {
    answer
        .decisions
        .iter()
        .any(|d| matches!(d.decision, Relation::Update | Relation::Merge))
}

fn applied_for(answer: &RelateAnswer) -> &'static str {
    if needs_replacement(answer) {
        "chosen"
    } else if answer
        .decisions
        .iter()
        .any(|d| d.decision == Relation::Skip)
    {
        "skipped"
    } else {
        "none"
    }
}

fn mean_probability(asked: &Asked, neighbours: &[NeighbourLesson]) -> f64 {
    let ps: Vec<f64> = neighbours
        .iter()
        .filter_map(|n| asked.choice(&relation_key(n.id)))
        .map(|(_, p)| p)
        .chain(asked.choice(HOME_KEY).map(|(_, p)| p))
        .collect();
    if ps.is_empty() {
        return 0.0;
    }
    ps.iter().sum::<f64>() / ps.len() as f64
}

pub struct Proposal<'a> {
    pub key: String,
    pub rule: &'a str,
    pub subject: DecisionSubject,
}

pub struct Related {
    pub answer: RelateAnswer,
    pub asked: Asked,
}

pub fn repeat_settled(jev: &Jev, proposal: Proposal<'_>, twin: &NeighbourLesson) -> Option<Asked> {
    if !jev.decider.applies() {
        return None;
    }
    let twins = std::slice::from_ref(twin);
    let items = neighbour_items(&proposal.key, proposal.rule, twins);
    let key = relation_key(twin.id);
    let mut asked_questions = questions(twins, &[]);
    asked_questions.retain(|question, _| *question == key);
    let skip = Relation::Skip.code().to_owned();
    let answers = BTreeMap::from([(
        key,
        Answer::Choice {
            choice: skip.clone(),
            probabilities: BTreeMap::from([(skip, 1.0)]),
            confidence: Some(1.0),
        },
    )]);
    Some(jev.decider.settled_by_rule(
        RELATE_SET,
        &with_features(state(proposal.rule, twins, &[]), &items),
        &asked_questions,
        &about(
            proposal.subject,
            Some(proposal.key),
            &items,
            sources(twins, &[]),
        ),
        ByRule {
            rule: "same_words",
            answers,
        },
    ))
}

async fn mark(
    jev: &Jev,
    asked: &Asked,
    applied: &'static str,
    neighbours: &[NeighbourLesson],
    effects: &[ItemEffect],
) {
    let composed = asked.composed(json!({ "score": mean_probability(asked, neighbours) }));
    jev.decider
        .mark_items(asked, composed, applied, effects)
        .await;
}

pub async fn note_verdict(
    jev: &Jev,
    (answer, asked): (&RelateAnswer, &Asked),
    verdict: &WriteTimeVerdict,
    proposal: &str,
    neighbours: &[NeighbourLesson],
) {
    let effects = effects(asked, answer, verdict, proposal);
    mark(jev, asked, applied_for(answer), neighbours, &effects).await;
}

pub async fn relate_answer(
    jev: &Jev,
    proposal: Proposal<'_>,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
) -> Option<Related> {
    if jev.is_tripped() {
        return None;
    }
    let Proposal { key, rule, subject } = proposal;
    let mut items: Vec<Item> = neighbour_items(&key, rule, neighbours);
    items.extend(placement_items(&key, None, rule, shown));
    let subject = about(subject, Some(key), &items, sources(neighbours, shown));
    let asked = jev
        .decider
        .ask(
            RELATE_SET,
            with_features(state(rule, neighbours, shown), &items),
            questions(neighbours, shown),
            subject,
            json!({ "min_skip": MIN_SKIP, "min_replace": MIN_REPLACE, "min_persona": MIN_PERSONA }),
        )
        .await;
    if asked.failed() {
        jev.trip();
    }
    let composed = compose(&asked, rule, neighbours, shown);
    match composed {
        Some(answer) if jev.decider.applies() => Some(Related { answer, asked }),
        shadow => {
            let applied = shadow.as_ref().map_or("none", applied_for);
            mark(jev, &asked, applied, neighbours, &[]).await;
            None
        }
    }
}

pub async fn placement_answer(
    jev: &Jev,
    lesson: &LessonToPlace<'_>,
    shown: &[GuidanceRow],
    (lesson_id, revision, subject): (i64, i32, DecisionSubject),
) -> Option<PlacementAnswer> {
    if jev.is_tripped() {
        return None;
    }
    let state = json!({
        "lesson": head_chars(lesson.text.trim(), LESSON_CHARS),
        "kind": lesson.kind,
        "topic": lesson.topic,
        "scoped_to_agent": lesson.agent_name,
        "shown_documents": document_cards(shown),
    });
    let key = keys::lesson(lesson_id, revision);
    let items: Vec<Item> = placement_items(&key, Some(revision), lesson.text, shown)
        .into_iter()
        .map(|item| item.group(keys::family(lesson_id)))
        .collect();
    let asked = jev
        .decider
        .ask(
            PLACE_SET,
            with_features(state, &items),
            placement_questions(shown),
            about(subject, Some(key), &items, sources(&[], shown)),
            json!({ "min_persona": MIN_PERSONA }),
        )
        .await;
    if asked.failed() {
        jev.trip();
    }
    let composed = placement_from(&asked, shown);
    let applied = composed.as_ref().map_or("none", |_| "chosen");
    let score = asked.choice(HOME_KEY).map_or(0.0, |(_, p)| p);
    let effects = if jev.decider.applies() && composed.is_some() {
        let placed = placement::resolve(composed.as_ref(), shown, &mut Vec::new());
        placement_effects(&asked, Some(&placed), &format!("lesson:{lesson_id}"))
    } else {
        Vec::new()
    };
    jev.decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score, "lesson_ids": [lesson_id] })),
            applied,
            &effects,
        )
        .await;
    composed.filter(|_| jev.decider.applies())
}

#[cfg(test)]
#[path = "relate_pick_tests.rs"]
mod tests;
