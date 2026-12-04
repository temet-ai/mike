use bytes::Bytes;
use serde_json::json;
use uuid::Uuid;

use super::{StageBody, StageContext, is_session_own_lane};
use crate::held_blocks::{self, Observation, Observed};
use crate::store::persistence::{PersistError, PersistHandle};

pub const STAGE: &str = "held_blocks";
pub const REPEAT: &str = "injection_repeat";
pub const MISSED: &str = "injection_replay_missed";
const LOAD_BUDGET: std::time::Duration = std::time::Duration::from_millis(300);

pub async fn begin(ctx: &StageContext<'_>, incoming: &[u8]) {
    if !is_session_own_lane(ctx) {
        return;
    }
    load(ctx).await;
    held_blocks::begin(ctx.session_id, ctx.request_id.as_u64(), incoming);
}

async fn load(ctx: &StageContext<'_>) {
    if held_blocks::knows(ctx.session_id) {
        return;
    }
    let Some(persist) = ctx.state.persist() else {
        return;
    };
    let loaded = tokio::time::timeout(LOAD_BUDGET, persist.load_held_blocks(ctx.session_id)).await;
    if let Some(problem) = load_problem(loaded) {
        tracing::warn!(session_id = ctx.session_id, error = %problem, "held blocks: load failed");
    }
}

fn load_problem(
    loaded: Result<Result<bool, PersistError>, tokio::time::error::Elapsed>,
) -> Option<String> {
    match loaded {
        Ok(Ok(_)) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(_) => Some(format!(
            "ran past its {} ms budget",
            LOAD_BUDGET.as_millis()
        )),
    }
}

pub fn observe(ctx: &StageContext<'_>, body: &mut StageBody) {
    if !is_session_own_lane(ctx) {
        return;
    }
    let request_id = ctx.request_id.as_u64();
    let persist = ctx.state.persist().cloned();
    let session = ctx.session_id.parse::<Uuid>().ok();
    match held_blocks::observe(ctx.session_id, request_id, body.original(), body.body()) {
        Observed::Recorded(observation) => {
            record_repeats(body, &observation);
            if let (Some(persist), Some(session)) = (persist, session) {
                spawn_keep(persist, session, request_id, observation);
            }
        }
        Observed::RootUnknown => {
            if let (Some(persist), Some(session)) = (persist, session) {
                spawn_restore(
                    persist,
                    session,
                    request_id,
                    body.original().clone(),
                    body.body().clone(),
                );
            }
        }
        Observed::NotARequest => {}
    }
}

fn record_repeats(body: &mut StageBody, observation: &Observation) {
    record_kind(body, observation.root, REPEAT, observation.repeats());
    record_kind(body, observation.root, MISSED, observation.missed());
}

fn record_kind<'a>(
    body: &mut StageBody,
    root: u64,
    reason: &str,
    found: impl Iterator<Item = &'a crate::held_blocks::Delivered>,
) {
    let repeats: Vec<serde_json::Value> = found
        .map(|d| {
            json!({
                "source": d.key.source,
                "carrier": d.carrier.as_str(),
                "repeat_of_request_id": d.repeat_of,
            })
        })
        .collect();
    if repeats.is_empty() {
        return;
    }
    tracing::warn!(
        reason,
        blocks = repeats.len(),
        "a session's blocks were repeated or not replayed"
    );
    body.decline(
        STAGE,
        reason,
        json!({ "root_request_id": root, "blocks": repeats }),
    );
}

fn spawn_keep(persist: PersistHandle, session: Uuid, request_id: u64, observation: Observation) {
    if observation.delivered.is_empty() {
        return;
    }
    tokio::spawn(async move {
        keep(&persist, session, request_id, &observation).await;
    });
}

async fn keep(persist: &PersistHandle, session: Uuid, request_id: u64, observation: &Observation) {
    if let Err(error) = persist
        .record_injected_blocks(
            session,
            request_id,
            observation.root,
            &observation.delivered,
        )
        .await
    {
        tracing::warn!(session_id = %session, %error, "held blocks: write failed");
    }
}

fn spawn_restore(
    persist: PersistHandle,
    session: Uuid,
    request_id: u64,
    original: Bytes,
    sent: Bytes,
) {
    tokio::spawn(async move {
        let id = session.to_string();
        match persist.latest_held_blocks(session).await {
            Ok(Some(rows)) => held_blocks::restore(&id, rows.root, rows.held),
            Ok(None) => {}
            Err(error) => tracing::warn!(session_id = %id, %error, "held blocks: restore failed"),
        }
        if let Observed::Recorded(observation) =
            held_blocks::adopt(&id, request_id, &original, &sent)
        {
            keep(&persist, session, request_id, &observation).await;
        }
    });
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
