use std::cell::{Cell, RefCell};
use std::future::Future;

use chrono::NaiveDate;
use serde_json::Value;

use super::answers::Answers;
use crate::llm::error::Refusal;
use crate::llm::model_ref::Provider;
use crate::llm::{LlmError, LlmRole};
use crate::store::persistence::scoped_work::inputs::{Completion, Input, Progress};
use crate::store::persistence::{PersistError, PersistHandle};

struct Run {
    db: PersistHandle,
    input: Input,
    blocked: RefCell<Option<Completion>>,
    refused_by: RefCell<Option<String>>,
    answers: RefCell<Answers>,
    paid_call: Cell<Option<NaiveDate>>,
}

tokio::task_local! {static RUN:Run;}

pub fn current() -> Option<Input> {
    RUN.try_with(|r| r.input.clone()).ok()
}

pub fn blocked() -> Option<Completion> {
    RUN.try_with(|r| *r.blocked.borrow()).ok().flatten()
}

pub fn postpone(outcome: Completion) {
    let _ = RUN.try_with(|r| {
        r.blocked.borrow_mut().get_or_insert(outcome);
    });
}

pub fn kept_answer(fingerprint: &str) -> Option<Value> {
    RUN.try_with(|r| r.answers.borrow_mut().next(fingerprint))
        .ok()
        .flatten()
}

pub fn keep_answer(fingerprint: &str, answer: impl FnOnce() -> Option<Value>) {
    let _ = RUN.try_with(|r| {
        if let Some(answer) = answer() {
            r.answers.borrow_mut().keep(fingerprint, answer);
        }
    });
}

pub fn spend_call() -> bool {
    RUN.try_with(|r| r.paid_call.take().is_some())
        .unwrap_or(false)
}

fn refused_by(resource: &str, cause: &str) {
    let _ = RUN.try_with(|r| {
        r.refused_by
            .borrow_mut()
            .get_or_insert_with(|| match cause {
                "" => resource.to_owned(),
                cause => format!("{resource}: {cause}"),
            });
    });
}

pub async fn scoped<F: Future<Output = Completion>>(
    db: &PersistHandle,
    job: &Input,
    f: F,
) -> Completion {
    let run = Run {
        db: db.clone(),
        input: job.clone(),
        blocked: RefCell::default(),
        refused_by: RefCell::default(),
        answers: RefCell::new(Answers::saved(job.answers.as_ref())),
        paid_call: Cell::new(job.paid_call),
    };
    RUN.scope(run, async {
        let result = f.await;
        let outcome = blocked().unwrap_or(result);
        if matches!(outcome, Completion::Wait(..)) {
            save_progress(db, job).await;
        }
        return_unspent_call(db).await;
        outcome
    })
    .await
}

async fn save_progress(db: &PersistHandle, job: &Input) {
    let progress = RUN.with(|r| Progress {
        answers: r.answers.borrow().unsaved(),
        refused_by: r.refused_by.borrow().clone(),
    });
    if progress.is_empty() {
        return;
    }
    if let Err(error) = job.save_progress(db, &progress).await {
        tracing::warn!(%error, input = job.item, "could not keep the answers of a waiting input");
    }
}

async fn return_unspent_call(db: &PersistHandle) {
    let Some(day) = RUN.with(|r| r.paid_call.take()) else {
        return;
    };
    if let Err(error) = db.return_proposer_call(day).await {
        tracing::warn!(%error, %day, "could not give back an unspent lesson proposer call");
    }
}

struct Paused {
    resource: String,
    cause: String,
    seconds: i32,
}

async fn paused(db: &PersistHandle, provider: Provider, role: LlmRole) -> Option<Paused> {
    let keys = vec![
        provider.as_str().to_owned(),
        format!("{}/{}", provider.as_str(), role.label()),
    ];
    sqlx::query_as!(
        Paused,
        r#"SELECT resource,cause,ceil(extract(epoch FROM until_at-now()))::int AS "seconds!"
         FROM state.session_resource_pause
         WHERE resource=ANY($1) AND until_at>now() ORDER BY until_at DESC LIMIT 1"#,
        &keys
    )
    .fetch_optional(db.pool())
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read resource pauses");
        Some(Paused {
            resource: provider.as_str().to_owned(),
            cause: "unavailable".to_owned(),
            seconds: 30,
        })
    })
}

pub async fn check_resource(provider: Provider, role: LlmRole) -> Result<(), LlmError> {
    let Ok(db) = RUN.try_with(|r| r.db.clone()) else {
        return Ok(());
    };
    let Some(pause) = paused(&db, provider, role).await else {
        return Ok(());
    };
    refused_by(&pause.resource, &pause.cause);
    postpone(Completion::Wait("resource_refused", pause.seconds));
    Err(LlmError::ProviderUnavailable {
        model: role.label().to_owned(),
        provider: provider.as_str(),
        missing: "waiting on shared admission".into(),
    })
}

fn ends_the_check(error: &LlmError, role: LlmRole) -> bool {
    role == LlmRole::Steerer && matches!(error, LlmError::AccountRefused { .. })
}

pub async fn refused(error: &LlmError, provider: Provider, role: LlmRole) {
    let Ok(db) = RUN.try_with(|r| r.db.clone()) else {
        return;
    };
    let Some(scope) = error.refusal() else { return };
    if ends_the_check(error, role) {
        return;
    }
    let cause = error.limit_name();
    if matches!(
        error,
        LlmError::PlanLeftToSessions { .. } | LlmError::AccountRefused { .. }
    ) {
        refused_by(provider.as_str(), cause);
        postpone(Completion::Wait("resource_refused", scope.wait_secs()));
        return;
    }
    let (resource, delay) = match scope {
        Refusal::Session(session, secs) => {
            postpone(Completion::Wait("session_cap", secs));
            (format!("session/{session}"), secs)
        }
        Refusal::Provider(secs) => (provider.as_str().to_owned(), secs),
        Refusal::Role(secs) => (format!("{}/{}", provider.as_str(), role.label()), secs),
    };
    refused_by(&resource, cause);
    postpone(Completion::Wait("resource_refused", delay));
    if let Err(e) = sqlx::query!(
        "INSERT INTO state.session_resource_pause AS p(resource,until_at,cause)
         VALUES ($1,now()+make_interval(secs=>$2::int),$3)
         ON CONFLICT(resource) DO UPDATE SET until_at=greatest(p.until_at,excluded.until_at),
            cause=CASE WHEN excluded.until_at>p.until_at THEN excluded.cause ELSE p.cause END",
        resource,
        delay,
        cause
    )
    .execute(db.pool())
    .await
    {
        tracing::warn!(error = %e, "could not save resource pause");
    }
}

pub async fn lock_current(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    actor: &str,
) -> Result<Option<Input>, PersistError> {
    let Some(job) = current().filter(|i| i.claim.key.actor.kind == actor) else {
        return Ok(None);
    };
    if blocked().is_some() {
        return Err(PersistError::DataInvariant("session input deferred".into()));
    }
    job.lock(tx).await?;
    Ok(Some(job))
}
