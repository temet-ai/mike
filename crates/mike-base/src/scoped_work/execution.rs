use std::cell::RefCell;
use std::future::Future;

use crate::llm::error::Refusal;
use crate::llm::model_ref::Provider;
use crate::llm::{LlmError, LlmRole};
use crate::store::persistence::scoped_work::inputs::{Completion, Input};
use crate::store::persistence::{PersistError, PersistHandle};

struct Run {
    db: PersistHandle,
    input: Input,
    blocked: RefCell<Option<Completion>>,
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

pub async fn scoped<F: Future<Output = Completion>>(
    db: &PersistHandle,
    job: &Input,
    f: F,
) -> Completion {
    let run = Run {
        db: db.clone(),
        input: job.clone(),
        blocked: RefCell::default(),
    };
    RUN.scope(run, async {
        let result = f.await;
        blocked().unwrap_or(result)
    })
    .await
}

pub async fn check_resource(provider: Provider, role: LlmRole) -> Result<(), LlmError> {
    let Ok(db) = RUN.try_with(|r| r.db.clone()) else {
        return Ok(());
    };
    let keys = vec![
        provider.as_str().to_owned(),
        format!("{}/{}", provider.as_str(), role.label()),
    ];
    let paused = sqlx::query_scalar!(
        "SELECT ceil(extract(epoch FROM until_at-now()))::int FROM state.session_resource_pause
         WHERE resource=ANY($1) AND until_at>now() ORDER BY until_at DESC LIMIT 1",
        &keys
    )
    .fetch_optional(db.pool())
    .await;
    let seconds = match paused {
        Ok(None) => return Ok(()),
        Ok(Some(wait)) => wait.unwrap_or(60),
        Err(_) => 30,
    };
    postpone(Completion::Wait("resource_refused", seconds));
    Err(LlmError::ProviderUnavailable {
        model: role.label().to_owned(),
        provider: provider.as_str(),
        missing: "waiting on shared admission".into(),
    })
}

pub async fn refused(error: &LlmError, provider: Provider, role: LlmRole) {
    let Ok(db) = RUN.try_with(|r| r.db.clone()) else {
        return;
    };
    let Some(scope) = error.refusal() else { return };
    let (resource, delay) = match scope {
        Refusal::Session(session, secs) => {
            postpone(Completion::Wait("session_cap", secs));
            (format!("session/{session}"), secs)
        }
        Refusal::Provider(secs) => (provider.as_str().to_owned(), secs),
        Refusal::Role(secs) => (format!("{}/{}", provider.as_str(), role.label()), secs),
    };
    postpone(Completion::Wait("resource_refused", delay));
    if let Err(e) = sqlx::query!(
        "INSERT INTO state.session_resource_pause AS p(resource,until_at)
         VALUES ($1,now()+make_interval(secs=>$2::int))
         ON CONFLICT(resource) DO UPDATE SET until_at=greatest(p.until_at,excluded.until_at)",
        resource,
        delay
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
