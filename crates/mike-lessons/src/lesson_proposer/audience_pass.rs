use std::collections::BTreeMap;
use std::future::Future;

use serde::Serialize;
use serde_json::{Value, json};

use super::ProposerDeps;
use super::maintenance::{self, Reservation};
use crate::lesson_cache::LessonAudience;
use crate::llm::decisions::Question;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::audience::LessonForAudience;
use crate::store::persistence::lessons::maintenance_budget::MaintenancePass;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

pub const POINT: &str = "lesson_audience";
pub const QUESTION_SET: &str = "lesson_audience_v1";
pub const AUDIENCES_PER_TICK: i64 = 10;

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

impl AudienceReport {
    fn got_no_answer(&self) -> bool {
        self.unanswered > 0 && self.decided + self.failed == 0
    }
}

#[async_trait::async_trait]
pub trait Asker: Send + Sync {
    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked;

    fn applies(&self) -> bool {
        true
    }

    async fn mark(&self, _asked: &Asked, _decided: Value) {}
}

struct JevAsker {
    decider: Decider,
}

#[async_trait::async_trait]
impl Asker for JevAsker {
    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked {
        self.decider
            .ask(
                QUESTION_SET,
                state(lessons),
                questions(lessons),
                DecisionSubject::default(),
                json!({}),
            )
            .await
    }

    fn applies(&self) -> bool {
        self.decider.applies()
    }

    async fn mark(&self, asked: &Asked, decided: Value) {
        let nothing_decided = decided.as_object().is_none_or(serde_json::Map::is_empty);
        let applied = if nothing_decided { "none" } else { "chosen" };
        self.decider.mark(asked, decided, applied).await;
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

pub fn audience_of(asked: &Asked, lesson_id: i64) -> Option<LessonAudience> {
    let (code, _) = asked.choice(&key(lesson_id))?;
    LessonAudience::from_code(Some(code))
}

pub async fn run_pass(deps: &ProposerDeps<'_>) -> AudienceReport {
    let Some(decider) = deps.decisions.and_then(|env| env.decider(POINT)) else {
        return AudienceReport::default();
    };
    let asker = JevAsker { decider };
    let report = decide_batch(deps.persist, &asker, || {
        maintenance::reserve(deps, MaintenancePass::Audience)
    })
    .await;
    if report.got_no_answer() {
        maintenance::give_back(deps, MaintenancePass::Audience).await;
    }
    report
}

pub async fn decide_batch<R, F>(
    persist: &PersistHandle,
    asker: &dyn Asker,
    reserve: R,
) -> AudienceReport
where
    R: FnOnce() -> F,
    F: Future<Output = Reservation>,
{
    let mut report = AudienceReport::default();
    let lessons = undecided(persist).await;
    if lessons.is_empty() || !asker.applies() {
        return report;
    }
    match reserve().await {
        Reservation::Reserved => {}
        Reservation::Refused => {
            report.budget_exhausted = true;
            return report;
        }
        Reservation::Failed => return report,
    }
    let asked = asker.ask(&lessons).await;
    if let Some(error) = asked.error.as_deref() {
        log_question_failed(error, lessons.len());
        report.unanswered = lessons.len() as u64;
        return report;
    }
    let mut decided = serde_json::Map::new();
    for lesson in &lessons {
        if let Some(audience) = store_one(persist, lesson.id, &asked, &mut report).await {
            decided.insert(lesson.id.to_string(), json!(audience.code()));
        }
    }
    asker.mark(&asked, Value::Object(decided)).await;
    report
}

async fn undecided(persist: &PersistHandle) -> Vec<LessonForAudience> {
    persist
        .lessons()
        .lessons_without_audience(AUDIENCES_PER_TICK)
        .await
        .unwrap_or_else(|error| {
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
) -> Option<LessonAudience> {
    let Some(audience) = audience_of(asked, lesson_id) else {
        log_left_open(lesson_id);
        report.unanswered += 1;
        return None;
    };
    let stored = persist
        .lessons()
        .set_lesson_audience(lesson_id, audience.code())
        .await;
    if let Err(error) = stored {
        log_store_failed(lesson_id, &error);
        report.failed += 1;
        return None;
    }
    report.decided += 1;
    Some(audience)
}

fn log_store_failed(lesson_id: i64, error: &crate::store::persistence::PersistError) {
    tracing::warn!(%error, lesson_id, "lesson_proposer: lesson audience could not be stored");
}

fn log_left_open(lesson_id: i64) {
    tracing::info!(
        lesson_id,
        "lesson_proposer: the audience answer left this lesson out; it is asked about again"
    );
}

#[cfg(test)]
#[path = "audience_pass_tests.rs"]
mod tests;
