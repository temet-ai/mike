use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Value, json};

use super::ProposerDeps;
use super::heard::{FAILURES_BEFORE_STOP, Heard, heard};
use super::maintenance::{self, Reservation};
use crate::lesson_cache::LessonAudience;
use crate::lesson_evidence::asking::{Features, Item, about, lesson_source, with_features};
use crate::lesson_evidence::{keys, wording};
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::trace::ItemEffect;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::audience::LessonForAudience;
use crate::store::persistence::lessons::changes::Cause;
use crate::store::persistence::lessons::maintenance_budget::MaintenancePass;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "lesson_audience";
pub const QUESTION_SET: &str = "lesson_audience_v1";
pub const AUDIENCES_PER_TICK: i64 = 10;
pub const MIN_ANY: f64 = 0.6;
const NOT_SURE: &str = "not_sure_enough_to_widen";
const CONSUMER: &str = "lesson_audience";

const OPTIONS: &[(&str, &str)] = &[
    (
        "operator",
        "For the session a person types into and works in with the operator: the lesson addresses or quotes the operator (Dawid), says how to talk to, report to or ask the operator, or is about a run, fleet or session that the person's session set going or watches.",
    ),
    (
        "any",
        "For any session doing that work, a session a program started that follows a written brief and that nobody types into included: the lesson is about the code, tools, commands, machines, checks or data the work uses.",
    ),
];

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct AudienceReport {
    pub decided: u64,
    pub unanswered: u64,
    pub failed: u64,
    pub budget_exhausted: bool,
}

#[async_trait::async_trait]
pub trait Asker: Send + Sync {
    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked;

    fn applies(&self) -> bool {
        true
    }

    async fn mark(&self, _asked: &Asked, _decided: Value, _effects: &[ItemEffect]) {}

    async fn reserve(&self) -> Reservation {
        Reservation::Reserved
    }

    async fn give_back(&self) {}
}

struct JevAsker<'a> {
    decider: Decider,
    deps: &'a ProposerDeps<'a>,
}

#[async_trait::async_trait]
impl Asker for JevAsker<'_> {
    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked {
        let items = items(lessons);
        let sources = lessons
            .iter()
            .map(|l| lesson_source(l.id, Some(l.revision)))
            .collect();
        self.decider
            .ask(
                QUESTION_SET,
                with_features(state(lessons), &items),
                questions(lessons),
                about(DecisionSubject::default(), None, &items, sources),
                json!({ "min_any": MIN_ANY }),
            )
            .await
    }

    fn applies(&self) -> bool {
        self.decider.applies()
    }

    async fn mark(&self, asked: &Asked, decided: Value, effects: &[ItemEffect]) {
        let nothing_decided = decided.as_object().is_none_or(serde_json::Map::is_empty);
        let applied = if nothing_decided { "none" } else { "chosen" };
        self.decider
            .mark_items(asked, decided, applied, effects)
            .await;
    }

    async fn reserve(&self) -> Reservation {
        maintenance::reserve(self.deps, MaintenancePass::Audience).await
    }

    async fn give_back(&self) {
        maintenance::give_back(self.deps, MaintenancePass::Audience).await;
    }
}

pub fn key(lesson_id: i64) -> String {
    format!("audience_{lesson_id}")
}

pub fn state(lessons: &[LessonForAudience]) -> Value {
    let lessons: serde_json::Map<String, Value> = lessons
        .iter()
        .map(|lesson| {
            (
                lesson.id.to_string(),
                json!({ "kind": lesson.kind, "text": lesson.text, "topic": lesson.topic }),
            )
        })
        .collect();
    json!({ "lessons": lessons })
}

pub fn questions(lessons: &[LessonForAudience]) -> BTreeMap<String, Question> {
    lessons
        .iter()
        .map(|lesson| {
            let id = lesson.id;
            (
                key(id),
                choice(
                    &format!(
                        "Which sessions is the lesson at `lessons.{id}` written for? A lesson for the operator's session would contradict the brief of an unattended stage session."
                    ),
                    OPTIONS,
                ),
            )
        })
        .collect()
}

fn features(lesson: &LessonForAudience) -> Features {
    let mut found = wording::features(&lesson.text);
    for kind in ["correction", "convention", "warning", "preference"] {
        let is = f64::from(u8::from(lesson.kind == kind));
        found.insert(format!("kind_{kind}"), json!(is));
    }
    found
}

pub fn items(lessons: &[LessonForAudience]) -> Vec<Item> {
    lessons
        .iter()
        .map(|lesson| {
            Item::new(key(lesson.id), keys::lesson(lesson.id, lesson.revision))
                .revision(lesson.revision)
                .group(keys::family(lesson.id))
                .features(features(lesson))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub audience: LessonAudience,
    pub narrowed: bool,
}

pub fn audience_of(asked: &Asked, lesson_id: i64) -> Option<Decided> {
    let (code, p) = asked.choice(&key(lesson_id))?;
    let answered = LessonAudience::from_code(Some(code))?;
    let narrowed = answered == LessonAudience::Any && p < MIN_ANY;
    Some(Decided {
        audience: if narrowed {
            LessonAudience::Operator
        } else {
            answered
        },
        narrowed,
    })
}

fn effect(lesson_id: i64, decided: &Decided) -> ItemEffect {
    let mut effect = ItemEffect::new(key(lesson_id), CONSUMER, decided.audience.code());
    effect.effective = Some(json!(decided.audience.code()));
    effect.overridden_by = decided.narrowed.then(|| NOT_SURE.to_owned());
    effect.destination = Some(format!("lesson:{lesson_id}"));
    effect
}

pub async fn run_pass(deps: &ProposerDeps<'_>) -> AudienceReport {
    let Some(decider) = deps.decisions.and_then(|env| env.decider(POINT)) else {
        return AudienceReport::default();
    };
    decide_batch(deps.persist, &JevAsker { decider, deps }).await
}

pub async fn decide_batch(persist: &PersistHandle, asker: &dyn Asker) -> AudienceReport {
    let mut report = AudienceReport::default();
    if !asker.applies() {
        return report;
    }
    let lessons = undecided(persist).await;
    if lessons.is_empty() {
        return report;
    }
    let joined = ask(persist, asker, &lessons, &mut report).await;
    if joined.is_some_and(Heard::is_the_calls_own_failure) && lessons.len() > 1 {
        ask_one_by_one(persist, asker, &lessons, &mut report).await;
    }
    if !report.budget_exhausted {
        report.unanswered = lessons.len() as u64 - report.decided - report.failed;
    }
    report
}

async fn ask_one_by_one(
    persist: &PersistHandle,
    asker: &dyn Asker,
    lessons: &[LessonForAudience],
    report: &mut AudienceReport,
) {
    let mut failures_in_a_row = 0;
    for lesson in lessons {
        if failures_in_a_row >= FAILURES_BEFORE_STOP {
            return;
        }
        let decided_before = report.decided;
        if ask(persist, asker, std::slice::from_ref(lesson), report)
            .await
            .is_none()
        {
            return;
        }
        if report.decided > decided_before {
            failures_in_a_row = 0;
        } else {
            failures_in_a_row += 1;
        }
    }
}

async fn ask(
    persist: &PersistHandle,
    asker: &dyn Asker,
    lessons: &[LessonForAudience],
    report: &mut AudienceReport,
) -> Option<Heard> {
    match asker.reserve().await {
        Reservation::Reserved => {}
        Reservation::Refused => {
            report.budget_exhausted = true;
            return None;
        }
        Reservation::Failed => return None,
    }
    let asked = asker.ask(lessons).await;
    let heard = heard(&asked);
    if heard.cost_no_answer() {
        asker.give_back().await;
    }
    if let Some(error) = asked.error.as_deref() {
        log_question_failed(error, lessons.len());
        return Some(heard);
    }
    let mut decided = serde_json::Map::new();
    let mut effects = Vec::new();
    for lesson in lessons {
        if let Some(stored) = store_one(persist, lesson.id, &asked, report).await {
            decided.insert(lesson.id.to_string(), json!(stored.audience.code()));
            effects.push(effect(lesson.id, &stored));
        }
    }
    asker.mark(&asked, Value::Object(decided), &effects).await;
    Some(heard)
}

async fn undecided(persist: &PersistHandle) -> Vec<LessonForAudience> {
    let lessons = persist.lessons();
    let found = async {
        let waiting = lessons
            .lessons_waiting_after_unusable_answers(POINT)
            .await?;
        lessons
            .lessons_without_audience(AUDIENCES_PER_TICK, &waiting)
            .await
    };
    found.await.unwrap_or_else(|error: crate::store::persistence::PersistError| {
        tracing::warn!(%error, "lesson_proposer: audience pass could not read lessons without an audience");
        Vec::new()
    })
}

fn log_question_failed(error: &str, lessons: usize) {
    tracing::warn!(error, lessons, "lesson_proposer: audience question failed");
}

async fn store_one(
    persist: &PersistHandle,
    lesson_id: i64,
    asked: &Asked,
    report: &mut AudienceReport,
) -> Option<Decided> {
    let Some(decided) = audience_of(asked, lesson_id) else {
        log_left_open(lesson_id);
        return None;
    };
    let stored = persist
        .lessons()
        .set_lesson_audience(
            lesson_id,
            decided.audience.code(),
            &Cause::of(
                if decided.narrowed { NOT_SURE } else { POINT },
                asked.attempt_id,
            ),
        )
        .await;
    if let Err(error) = stored {
        log_store_failed(lesson_id, &error);
        report.failed += 1;
        return None;
    }
    report.decided += 1;
    Some(decided)
}

fn log_store_failed(lesson_id: i64, error: &crate::store::persistence::PersistError) {
    tracing::warn!(%error, lesson_id, "lesson_proposer: lesson audience could not be stored");
}

fn log_left_open(lesson_id: i64) {
    tracing::info!(
        lesson_id,
        "lesson_proposer: the audience answer left this lesson out; it is asked about again later"
    );
}

#[cfg(test)]
#[path = "audience_pass_tests.rs"]
mod tests;
