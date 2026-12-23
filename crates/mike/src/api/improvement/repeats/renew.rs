use std::collections::HashSet;
use std::time::Duration;

use chrono::Utc;
use serde_json::Value;

use super::judge::Judge;
use super::{RepeatsResponse, Shape, compute_judged, since};
use crate::state::AppState;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::improvement::repeats::PushbackPrompt;
use crate::store::persistence::pool_classes::PoolClass;
use crate::store::persistence::{PersistError, PersistHandle};

const RENEW_AFTER: Duration = Duration::from_secs(15 * 60);
const RENEWAL_LIMIT: Duration = Duration::from_secs(4 * 60);
const CLAIM_FOR: Duration = Duration::from_secs(5 * 60);

pub(super) async fn last_result(
    state: &AppState,
    persist: &PersistHandle,
    shape: Shape,
) -> Result<RepeatsResponse, PersistError> {
    let last = persist.eval().repeat_result(shape.weeks).await?;
    let (due_after, shown) = match last {
        None => (Some(RENEW_AFTER), None),
        Some(kept) => match readable(kept.result, shape) {
            None => (Some(Duration::ZERO), None),
            result => ((kept.age >= RENEW_AFTER).then_some(RENEW_AFTER), result),
        },
    };
    if let Some(due_after) = due_after {
        renew_behind(state, persist, shape, due_after);
    }
    match shown {
        Some(result) => Ok(result),
        None => without_asking(state, persist, shape).await,
    }
}

pub(super) async fn without_asking(
    state: &AppState,
    persist: &PersistHandle,
    shape: Shape,
) -> Result<RepeatsResponse, PersistError> {
    let judge = Judge::that_remembers(state, persist);
    worked_out(judge.as_ref(), persist, shape).await
}

fn readable(result: Value, shape: Shape) -> Option<RepeatsResponse> {
    serde_json::from_value::<RepeatsResponse>(result)
        .ok()
        .filter(|kept| shape.made(kept))
}

fn renew_behind(state: &AppState, persist: &PersistHandle, shape: Shape, due_after: Duration) {
    let state = state.clone();
    let persist = persist.on(PoolClass::Background);
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        tokio::select! {
            () = shutdown.cancelled() => {}
            done = tokio::time::timeout(RENEWAL_LIMIT, renew(&state, &persist, shape, due_after)) => match done {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::warn!(%error, weeks = shape.weeks, "repeats: renewal failed"),
                Err(_) => tracing::warn!(weeks = shape.weeks, "repeats: renewal took too long"),
            }
        }
    });
}

async fn renew(
    state: &AppState,
    persist: &PersistHandle,
    shape: Shape,
    due_after: Duration,
) -> Result<(), PersistError> {
    let Some(claim) = persist
        .eval()
        .claim_repeat_renewal(shape.weeks, due_after, CLAIM_FOR)
        .await?
    else {
        return Ok(());
    };
    let judge = Judge::that_asks(state, persist);
    let result = worked_out(judge.as_ref(), persist, shape).await?;
    let stored = persist
        .eval()
        .store_repeat_result(shape.weeks, claim, &serde_json::to_value(&result)?)
        .await?;
    tracing::debug!(weeks = shape.weeks, stored, "repeats: renewed");
    Ok(())
}

fn each_message_once(
    sieved: Vec<PushbackPrompt>,
    labelled: Vec<PushbackPrompt>,
) -> Vec<PushbackPrompt> {
    let is_sieved: HashSet<i64> = sieved.iter().map(|p| p.turn_id).collect();
    let mut all = sieved;
    all.extend(
        labelled
            .into_iter()
            .filter(|p| !is_sieved.contains(&p.turn_id)),
    );
    all.sort_by_key(|p| (p.at, p.turn_id));
    all
}

async fn worked_out(
    judge: Option<&Judge>,
    persist: &PersistHandle,
    shape: Shape,
) -> Result<RepeatsResponse, PersistError> {
    let now = Utc::now();
    let from = since(now, shape.weeks);
    let labelled = persist.eval().list_pushback_prompts_with_vectors(from);
    let sieved = persist.eval().list_sieved_prompts(from);
    let (labelled, sieved) = tokio::try_join!(labelled, sieved)?;
    let prompts = each_message_once(sieved, labelled);
    compute_judged(judge, prompts, now, shape).await
}
