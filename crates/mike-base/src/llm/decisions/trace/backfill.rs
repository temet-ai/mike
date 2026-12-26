use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::application::{self, EffectRow};
use super::entry::{Asking, Attempt, Entry, Opportunity, Origin, answer_rows, role_of};
use super::receipts::{confirm_sent_lessons, observe_lessons};
use super::{ItemTrace, Trace, keys, store};
use crate::llm::decisions::record::{DecisionMode, DecisionSubject};
use crate::llm::decisions::{Answer, Question};
use crate::store::persistence::{PersistError, PersistHandle};

const JOB: &str = "decision_records";
const AT_ONCE: i64 = 200;
const A_PASS: i64 = 4_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BackfillPass {
    pub read: i64,
    pub added: u64,
    pub left_out: BTreeMap<&'static str, i64>,
    pub done: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct CatchUp {
    pub deliveries: u64,
    pub lessons_observed: i64,
    pub older: BackfillPass,
}

impl CatchUp {
    pub fn useful(&self) -> bool {
        self.deliveries > 0 || self.lessons_observed > 0 || self.older.added > 0
    }
}

pub async fn catch_up(persist: &PersistHandle) -> Result<CatchUp, PersistError> {
    Ok(CatchUp {
        deliveries: confirm_sent_lessons(persist).await?,
        lessons_observed: observe_lessons(persist).await?,
        older: fill_from_records(persist, A_PASS).await?,
    })
}

#[derive(sqlx::FromRow)]
struct Old {
    id: i64,
    created_at: DateTime<Utc>,
    point: String,
    mode: String,
    question_set: String,
    thresholds: Value,
    model_requested: String,
    state: Value,
    questions: Value,
    outcome: String,
    error: Option<String>,
    answers: Option<Value>,
    latency_ms: Option<i32>,
    composed: Option<Value>,
    applied: Option<String>,
    session_id: Option<i64>,
    operator_turn_id: Option<i64>,
    request_id: Option<i64>,
    evaluation_uuid: Option<Uuid>,
    intervention_uuid: Option<Uuid>,
    fleet_run_id: Option<i64>,
    seat: Option<String>,
    message_uuid: Option<Uuid>,
    check_receipt_id: Option<i64>,
    commit_sha: Option<String>,
    project_id: Option<i64>,
    machine_uuid: Option<Uuid>,
}

fn outcome_of(outcome: &str, answered: usize, asked: usize) -> &'static str {
    match outcome {
        "ok" if answered == asked => "answered",
        "ok" if answered > 0 => "partly_answered",
        "timeout" => "timeout",
        "http_error" => "http_error",
        "transport_error" => "transport_error",
        "schema_error" => "schema_error",
        _ => "refused",
    }
}

fn method_of(model: &str) -> &'static str {
    if model.starts_with("local/") {
        "local_model"
    } else {
        "outside_model"
    }
}

fn supplied_item(old: &Old) -> Option<String> {
    let id = old
        .composed
        .as_ref()?
        .pointer("/verdict/item_id")?
        .as_i64()?;
    (old.point == "supply_verdict").then(|| format!("supplied_item:{id}"))
}

impl Old {
    fn message_key(&self) -> Option<String> {
        if self.point != "correction_classifier" {
            return None;
        }
        let stage = self.state.get("stage").and_then(Value::as_str);
        keys::message_key(self.request_id, self.operator_turn_id, stage)
    }

    fn subject(&self, questions: &BTreeMap<String, Question>) -> DecisionSubject {
        let items = supplied_item(self).map(|item| {
            questions
                .keys()
                .map(|key| (key.clone(), ItemTrace::of(item.clone())))
                .collect()
        });
        DecisionSubject {
            session_id: self.session_id,
            operator_turn_id: self.operator_turn_id,
            request_id: self.request_id,
            evaluation_uuid: self.evaluation_uuid,
            intervention_uuid: self.intervention_uuid,
            fleet_run_id: self.fleet_run_id,
            seat: self.seat.clone(),
            message_uuid: self.message_uuid,
            check_receipt_id: self.check_receipt_id,
            commit_sha: self.commit_sha.clone(),
            project_id: self.project_id,
            trace: Trace {
                subject_key: self.message_key(),
                items: items.unwrap_or_default(),
                ..Trace::default()
            },
        }
    }

    fn entry(&self) -> Result<(Entry, Vec<EffectRow>), &'static str> {
        let questions: BTreeMap<String, Question> = serde_json::from_value(self.questions.clone())
            .map_err(|_| "its questions cannot be read")?;
        if questions.is_empty() {
            return Err("it asked nothing");
        }
        let answers: BTreeMap<String, Answer> = match &self.answers {
            Some(answers) => {
                serde_json::from_value(answers.clone()).map_err(|_| "its answers cannot be read")?
            }
            None => BTreeMap::new(),
        };
        let subject = self.subject(&questions);
        let mode = if self.mode == "on" {
            DecisionMode::On
        } else {
            DecisionMode::Shadow
        };
        let mut opportunity = Opportunity::of(
            &Asking {
                point: &self.point,
                variant: &self.question_set,
                state: &self.state,
                questions: &questions,
                subject: &subject,
                mode,
                at: self.created_at,
            },
            self.machine_uuid,
        );
        opportunity.captured = "backfill";
        opportunity.facts_are_kept_elsewhere();
        let rows = answer_rows(method_of(&self.model_requested), &answers);
        let answered = rows.iter().filter(|row| row.answer.is_some()).count();
        let attempt = Attempt {
            id: Uuid::new_v4(),
            role: role_of(mode),
            origin: Origin::Fresh,
            outcome: outcome_of(&self.outcome, answered, questions.len()),
            error: self.error.clone(),
            answerer: self.model_requested.clone(),
            answerer_revision: format!("{}+not_recorded", self.model_requested),
            record_id: Some(self.id),
            reused_record_id: None,
            thresholds: self.thresholds.clone(),
            asked_at: self.created_at,
            took_ms: self.latency_ms.and_then(|ms| u64::try_from(ms).ok()),
            deadline_ms: None,
            timing: None,
            answers: rows,
        };
        let effects = self.effects(attempt.id);
        let entry = Entry {
            opportunity,
            attempt: Some(attempt),
        };
        Ok((entry, effects))
    }

    fn effects(&self, attempt_id: Uuid) -> Vec<EffectRow> {
        let (Some(composed), Some(applied)) = (&self.composed, &self.applied) else {
            return Vec::new();
        };
        application::rows_at(
            attempt_id,
            &self.point,
            (composed, applied.as_str()),
            self.created_at,
        )
    }
}

pub async fn fill_from_records(
    persist: &PersistHandle,
    most: i64,
) -> Result<BackfillPass, PersistError> {
    let mut pass = BackfillPass::default();
    while pass.read < most && !pass.done {
        one_range(persist, &mut pass).await?;
    }
    Ok(pass)
}

async fn one_range(persist: &PersistHandle, pass: &mut BackfillPass) -> Result<(), PersistError> {
    let olds = older_records(persist).await?;
    let Some(lowest) = olds.iter().map(|old| old.id).min() else {
        pass.done = true;
        return finished(persist).await;
    };
    let mut entries = Vec::with_capacity(olds.len());
    let mut effects = Vec::new();
    let mut left_out: BTreeMap<&'static str, i64> = BTreeMap::new();
    for old in &olds {
        match old.entry() {
            Ok((entry, of_entry)) => {
                entries.push(entry);
                effects.extend(of_entry);
            }
            Err(reason) => *left_out.entry(reason).or_default() += 1,
        }
    }
    let added = store::write_entries(persist, &entries).await?;
    store::write_effects(persist, &effects).await?;
    let read = i64::try_from(olds.len()).unwrap_or(AT_ONCE);
    advance(persist, lowest, (read, added), &left_out).await?;
    pass.read += read;
    pass.added += added;
    for (reason, count) in left_out {
        *pass.left_out.entry(reason).or_default() += count;
    }
    Ok(())
}

async fn older_records(persist: &PersistHandle) -> Result<Vec<Old>, PersistError> {
    crate::metrics::time_db("decision_backfill_read", async move {
        Ok(sqlx::query_as(include_str!("sql/backfill_range.sql"))
            .bind(JOB)
            .bind(AT_ONCE)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn advance(
    persist: &PersistHandle,
    before_id: i64,
    (read, added): (i64, u64),
    left_out: &BTreeMap<&'static str, i64>,
) -> Result<(), PersistError> {
    crate::metrics::time_db("decision_backfill_advance", async move {
        sqlx::query(include_str!("sql/backfill_advance.sql"))
            .bind(JOB)
            .bind(before_id)
            .bind(read)
            .bind(i64::try_from(added).unwrap_or(i64::MAX))
            .bind(json!(left_out))
            .execute(persist.pool())
            .await?;
        Ok(())
    })
    .await
}

async fn finished(persist: &PersistHandle) -> Result<(), PersistError> {
    crate::metrics::time_db("decision_backfill_done", async move {
        sqlx::query(
            "INSERT INTO decisions.capture_backfills (job, before_id, done) VALUES ($1, 0, true)
             ON CONFLICT (job) DO UPDATE SET done = true, updated_at = now()
              WHERE NOT capture_backfills.done",
        )
        .bind(JOB)
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}
