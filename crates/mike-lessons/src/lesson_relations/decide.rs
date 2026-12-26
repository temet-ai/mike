use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use uuid::Uuid;

use super::evidence::{EvidenceBundle, EvidenceBundleParams};
use super::items::{asked_about, effects, items};
use super::rules::{Names, find_artifact_reference};
use super::schema::{AdjudicatorVerdict, ProposerVerdict};
use super::{KIND_CONTRADICTS, KIND_RECURS, KIND_REFINES, KIND_SUPERSEDES, RelationJudge};
use crate::lesson_evidence::asking::with_features;
use crate::lesson_evidence::pair::same_text;
use crate::llm::LlmError;
use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::point::{Asked, Decider, choice, noul};
use crate::llm::decisions::trace::ByRule;
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::lesson_relations::CandidateLessonPair;

pub const POINT: &str = "lesson_relation";
pub const QUESTION_SET: &str = "lesson_relation_v3";
pub const UNRELATED: &str = "unrelated";
pub const MIN_CITES: f64 = 0.7;
pub const MIN_RELATION: f64 = 0.5;
pub const MAX_DISTANCE: f64 = 0.4;
pub const RELATION_KEY: &str = "relation";
pub const CITES_KEY: &str = "cites";
const TEXT_CHARS: usize = 700;

const RELATIONS: &[(&str, &str)] = &[
    (
        KIND_SUPERSEDES,
        "The older lesson is wrong or out of date now: following it would be a mistake, because the newer one says to do it differently.",
    ),
    (
        KIND_REFINES,
        "Both lessons still hold and can be followed together: the newer one adds a detail, a case, a command, a path or a condition.",
    ),
    (
        KIND_RECURS,
        "The newer lesson only says the same thing again in other words, with nothing added.",
    ),
    (
        KIND_CONTRADICTS,
        "The two tell the assistant opposite things, and it is not clear which one holds.",
    ),
    (
        UNRELATED,
        "They are about different things, or only share a topic.",
    ),
];

pub struct PairJev {
    decider: Decider,
    answers_left: AtomicUsize,
}

impl PairJev {
    pub fn new(env: Option<&DecisionEnv>, max_calls: usize) -> Option<Self> {
        let env = env?;
        Some(Self {
            decider: env.decider(POINT)?,
            answers_left: AtomicUsize::new(max_calls),
        })
    }

    pub fn model(&self) -> &str {
        self.decider.model()
    }

    fn may_ask(&self) -> bool {
        self.answers_left.load(Ordering::Relaxed) > 0
    }

    fn answered(&self) {
        self.answers_left.fetch_sub(1, Ordering::Relaxed);
    }

    fn unanswered(&self) -> Decided {
        if self.decider.applies() {
            Decided::Unanswered
        } else {
            Decided::NotUsed
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cite {
    pub from_lesson_id: i64,
    pub to_lesson_id: i64,
    pub quote: String,
    pub char_start: usize,
    pub char_end: usize,
    pub certain: bool,
    pub says_it_replaces: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PairDecision {
    Cites {
        cite: Cite,
        from_lesson_id: i64,
        to_lesson_id: i64,
        kind: &'static str,
    },
    Relation {
        from_lesson_id: i64,
        to_lesson_id: i64,
        kind: &'static str,
        probability: f64,
    },
    Unrelated(f64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DecidedBy {
    pub record_id: Option<i64>,
    pub attempt_id: Option<Uuid>,
}

impl DecidedBy {
    pub fn note_in(&self, evidence: &mut serde_json::Map<String, Value>) {
        evidence.insert("decision_record_id".to_owned(), json!(self.record_id));
        evidence.insert("decision_attempt_id".to_owned(), json!(self.attempt_id));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decided {
    Answered(PairDecision, DecidedBy),
    Unanswered,
    NotUsed,
}

fn kind_code(code: &str) -> Option<&'static str> {
    [KIND_SUPERSEDES, KIND_REFINES, KIND_RECURS, KIND_CONTRADICTS]
        .into_iter()
        .find(|k| *k == code)
}

pub fn newer_first(pair: &CandidateLessonPair) -> (i64, i64) {
    let a_newer = (pair.lesson_a_created_at, pair.lesson_a_id)
        >= (pair.lesson_b_created_at, pair.lesson_b_id);
    if a_newer {
        (pair.lesson_a_id, pair.lesson_b_id)
    } else {
        (pair.lesson_b_id, pair.lesson_a_id)
    }
}

pub fn cite_of(pair: &CandidateLessonPair) -> Option<Cite> {
    let cite = |from: i64, text: &str, to: i64| {
        find_artifact_reference(text, to).map(|found| Cite {
            from_lesson_id: from,
            to_lesson_id: to,
            quote: found.quote,
            char_start: found.char_start,
            char_end: found.char_end,
            certain: found.names == Names::TheLesson,
            says_it_replaces: found.says_it_replaces,
        })
    };
    let by_b = cite(pair.lesson_b_id, &pair.lesson_b_text, pair.lesson_a_id);
    let by_a = cite(pair.lesson_a_id, &pair.lesson_a_text, pair.lesson_b_id);
    match (by_b, by_a) {
        (Some(b), Some(a)) if a.certain && !b.certain => Some(a),
        (b, a) => b.or(a),
    }
}

pub fn settled_by_the_text(
    pair: &CandidateLessonPair,
    cite: Option<&Cite>,
) -> Option<PairDecision> {
    let (newer, older) = newer_first(pair);
    if same_text(&pair.lesson_a_text, &pair.lesson_b_text) {
        return Some(PairDecision::Relation {
            from_lesson_id: newer,
            to_lesson_id: older,
            kind: KIND_RECURS,
            probability: 1.0,
        });
    }
    cite.filter(|c| c.certain && c.says_it_replaces)
        .map(|c| cited_as(c, None, pair))
}

pub fn cited_as(
    cite: &Cite,
    answered: Option<&'static str>,
    pair: &CandidateLessonPair,
) -> PairDecision {
    let ((from_lesson_id, to_lesson_id), kind) = match answered {
        _ if cite.says_it_replaces => ((cite.from_lesson_id, cite.to_lesson_id), KIND_SUPERSEDES),
        Some(kind) => (newer_first(pair), kind),
        None => ((cite.from_lesson_id, cite.to_lesson_id), KIND_REFINES),
    };
    PairDecision::Cites {
        cite: cite.clone(),
        from_lesson_id,
        to_lesson_id,
        kind,
    }
}

pub fn questions(pair: &CandidateLessonPair, cite: Option<&Cite>) -> BTreeMap<String, Question> {
    let (newer, older) = newer_first(pair);
    let mut out = BTreeMap::from([(
        RELATION_KEY.to_owned(),
        choice(
            &format!(
                "Two lessons tell an assistant how to work. Compare the newer lesson {newer} with the older lesson {older}. Which is true of the pair?"
            ),
            RELATIONS,
        ),
    )]);
    if let Some(c) = cite.filter(|c| !c.certain) {
        out.insert(
            CITES_KEY.to_owned(),
            noul(
                &format!(
                    "Lesson {} contains \"{}\". Does that text refer to lesson {} of this memory, rather than an issue, pull request, line or other numbered thing?",
                    c.from_lesson_id, c.quote, c.to_lesson_id
                ),
                "the text names the other lesson by its id",
                "the number is something else, such as an issue or a pull request",
            ),
        );
    }
    out
}

pub fn state(pair: &CandidateLessonPair, cite: Option<&Cite>) -> Value {
    let bundle = EvidenceBundle::build(EvidenceBundleParams {
        lesson_a_id: pair.lesson_a_id,
        lesson_a_text: head_chars(&pair.lesson_a_text, TEXT_CHARS),
        lesson_a_created_at: pair.lesson_a_created_at,
        lesson_b_id: pair.lesson_b_id,
        lesson_b_text: head_chars(&pair.lesson_b_text, TEXT_CHARS),
        lesson_b_created_at: pair.lesson_b_created_at,
        cosine_distance: pair.distance,
    });
    let (newer, older) = newer_first(pair);
    let markers = |spans: &[super::evidence::QuotedSpan]| -> Vec<&'static str> {
        spans.iter().map(|s| s.marker).collect()
    };
    json!({
        "newer_lesson_id": newer,
        "older_lesson_id": older,
        "lesson_a": { "id": bundle.lesson_a_id, "text": bundle.lesson_a_text, "recorded": bundle.lesson_a_created_at, "polarity_markers": markers(&bundle.lesson_a_spans) },
        "lesson_b": { "id": bundle.lesson_b_id, "text": bundle.lesson_b_text, "recorded": bundle.lesson_b_created_at, "polarity_markers": markers(&bundle.lesson_b_spans) },
        "cosine_distance": (pair.distance * 1000.0).round() / 1000.0,
        "id_mention": cite.map(|c| json!({ "in_lesson": c.from_lesson_id, "text": c.quote, "number_refers_to": c.to_lesson_id })),
    })
}

pub fn names_the_lesson(asked: &Asked) -> Option<bool> {
    asked.noul(CITES_KEY).map(|p| p >= MIN_CITES)
}

pub fn compose(
    asked: &Asked,
    pair: &CandidateLessonPair,
    cite: Option<&Cite>,
) -> Option<PairDecision> {
    if asked.failed() {
        return None;
    }
    let (code, probability) = asked.choice(RELATION_KEY)?;
    let (newer, older) = newer_first(pair);
    let related = code != UNRELATED && probability >= MIN_RELATION;
    if let Some(c) = cite
        && (c.certain || names_the_lesson(asked) == Some(true))
    {
        let answered = related.then(|| kind_code(code)).flatten();
        return Some(cited_as(c, answered, pair));
    }
    if !related {
        return Some(PairDecision::Unrelated(probability));
    }
    Some(PairDecision::Relation {
        from_lesson_id: newer,
        to_lesson_id: older,
        kind: kind_code(code)?,
        probability,
    })
}

fn applied(decision: Option<&PairDecision>) -> &'static str {
    match decision {
        Some(PairDecision::Cites { .. } | PairDecision::Relation { .. }) => "chosen",
        _ => "none",
    }
}

fn score(decision: Option<&PairDecision>) -> f64 {
    match decision {
        Some(PairDecision::Relation { probability, .. })
        | Some(PairDecision::Unrelated(probability)) => *probability,
        Some(PairDecision::Cites { .. }) => 1.0,
        None => 0.0,
    }
}

pub fn too_far(pair: &CandidateLessonPair, cite: Option<&Cite>) -> bool {
    cite.is_none() && pair.distance > MAX_DISTANCE
}

async fn by_the_text(
    jev: &PairJev,
    pair: &CandidateLessonPair,
    decision: &PairDecision,
) -> Option<Uuid> {
    let (rule, kind) = match decision {
        PairDecision::Relation { kind, .. } => ("same_words", *kind),
        PairDecision::Cites { kind, .. } => ("names_what_it_replaces", *kind),
        PairDecision::Unrelated(_) => return None,
    };
    let items = items(pair, None);
    let answers = BTreeMap::from([(
        RELATION_KEY.to_owned(),
        Answer::Choice {
            choice: kind.to_owned(),
            probabilities: BTreeMap::from([(kind.to_owned(), 1.0)]),
            confidence: Some(1.0),
        },
    )]);
    let asked = jev.decider.settled_by_rule(
        QUESTION_SET,
        &with_features(state(pair, None), &items),
        &questions(pair, None),
        &asked_about(pair, &items),
        ByRule { rule, answers },
    );
    jev.decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": 1.0 })),
            applied(Some(decision)),
            &effects(Some(decision), pair, &items, true),
        )
        .await;
    asked.attempt_id
}

pub async fn decide(jev: &PairJev, pair: &CandidateLessonPair) -> Decided {
    let cite = cite_of(pair);
    let by_rule = settled_by_the_text(pair, cite.as_ref())
        .or_else(|| too_far(pair, cite.as_ref()).then_some(PairDecision::Unrelated(1.0)));
    if let Some(decision) = by_rule {
        if !jev.decider.applies() {
            return Decided::NotUsed;
        }
        let attempt_id = by_the_text(jev, pair, &decision).await;
        let by = DecidedBy {
            record_id: None,
            attempt_id,
        };
        return Decided::Answered(decision, by);
    }
    if !jev.may_ask() {
        return jev.unanswered();
    }
    let items = items(pair, cite.as_ref());
    let asked = jev
        .decider
        .ask(
            QUESTION_SET,
            with_features(state(pair, cite.as_ref()), &items),
            questions(pair, cite.as_ref()),
            asked_about(pair, &items),
            json!({ "min_cites": MIN_CITES, "min_relation": MIN_RELATION }),
        )
        .await;
    let decision = compose(&asked, pair, cite.as_ref());
    if decision.is_some() {
        jev.answered();
    }
    jev.decider
        .mark_items(
            &asked,
            asked.composed(json!({ "score": score(decision.as_ref()) })),
            applied(decision.as_ref()),
            &effects(decision.as_ref(), pair, &items, jev.decider.applies()),
        )
        .await;
    match decision.filter(|_| jev.decider.applies()) {
        Some(decision) => {
            let by = DecidedBy {
                record_id: asked.record_id,
                attempt_id: asked.attempt_id,
            };
            Decided::Answered(decision, by)
        }
        None => jev.unanswered(),
    }
}

pub struct JevJudge<'a, J> {
    pub inner: &'a J,
    pub jev: Option<&'a PairJev>,
}

impl<J: RelationJudge> RelationJudge for JevJudge<'_, J> {
    fn propose(
        &self,
        prompt: &str,
    ) -> impl std::future::Future<Output = Result<ProposerVerdict, LlmError>> {
        self.inner.propose(prompt)
    }

    fn adjudicate(
        &self,
        prompt: &str,
    ) -> impl std::future::Future<Output = Result<AdjudicatorVerdict, LlmError>> {
        self.inner.adjudicate(prompt)
    }

    fn proposer_model(&self) -> &str {
        self.inner.proposer_model()
    }

    fn adjudicator_model(&self) -> &str {
        self.inner.adjudicator_model()
    }

    fn jev(&self) -> Option<&PairJev> {
        self.jev
    }
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
