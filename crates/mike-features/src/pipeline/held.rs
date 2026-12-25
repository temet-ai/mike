use std::sync::LazyLock;

use bytes::Bytes;
use chrono::{DateTime, Utc};
use mike_base::bounded_map::BoundedMap;
use serde_json::json;
use uuid::Uuid;

use super::{StageBody, StageContext, is_session_own_lane};
use crate::held_blocks::{self, Observation, Observed, RequestRef};
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::store::persistence::{PersistError, PersistHandle};
use mike_base::lesson_cache::supply_hold;
use mike_base::session_state::contexts::{ContextCause, ContextRow, ProxySighting};
use mike_base::session_state::current;
use mike_base::store::models::request_id::is_fallback;

pub const STAGE: &str = "held_blocks";
pub const REPEAT: &str = "injection_repeat";
pub const MISSED: &str = "injection_replay_missed";
const LOAD_BUDGET: std::time::Duration = std::time::Duration::from_millis(300);

pub async fn begin(ctx: &StageContext<'_>, incoming: &[u8]) {
    if !is_session_own_lane(ctx) {
        return;
    }
    STARTED.insert(ctx.request_id.as_u64(), Utc::now());
    load(ctx).await;
    let summary = held_blocks::begin(ctx.session_id, ctx.request_id.as_u64(), incoming);
    if summary.is_some_and(|summary| current::summary_is_new(ctx.session_id, &summary)) {
        supply_hold::forget_lessons(ctx.session_id);
    }
}

async fn load(ctx: &StageContext<'_>) {
    let Some(persist) = ctx.state.persist() else {
        return;
    };
    let blocks = async {
        if held_blocks::knows(ctx.session_id) {
            return Ok(true);
        }
        persist.load_held_blocks(ctx.session_id).await
    };
    let context = load_current_context(persist, ctx.session_id);
    let loaded = tokio::time::timeout(LOAD_BUDGET, async { tokio::join!(blocks, context) }).await;
    let problems = match loaded {
        Ok((blocks, context)) => [load_problem(Ok(blocks)), load_problem(Ok(context))],
        Err(elapsed) => [load_problem(Err(elapsed)), None],
    };
    for problem in problems.into_iter().flatten() {
        tracing::warn!(session_id = ctx.session_id, error = %problem, "held blocks and session context: load failed");
    }
}

async fn load_current_context(
    persist: &PersistHandle,
    session: &str,
) -> Result<bool, PersistError> {
    if current::known(session) {
        return Ok(true);
    }
    let Ok(uuid) = session.parse::<Uuid>() else {
        return Ok(false);
    };
    let row = persist.current_context_of(uuid).await?;
    if let Some(row) = row.clone() {
        current::remember(session, row);
    }
    Ok(row.is_some())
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

pub struct Pending {
    session: String,
    in_flight: u64,
    step: Step,
    bound: bool,
    started_at: DateTime<Utc>,
}

const STARTED_CAP: usize = 4096;

static STARTED: LazyLock<BoundedMap<u64, DateTime<Utc>>> =
    LazyLock::new(|| BoundedMap::new(STARTED_CAP));

enum Step {
    Keep(Observation),
    Restore { original: Bytes, sent: Bytes },
    Nothing,
}

pub fn observe(ctx: &StageContext<'_>, body: &mut StageBody) -> Option<Pending> {
    if !is_session_own_lane(ctx) {
        return None;
    }
    let in_flight = ctx.request_id.as_u64();
    settle_takes(ctx.session_id, body.original());
    let step = match held_blocks::observe(ctx.session_id, in_flight, body.original(), body.body()) {
        Observed::Recorded(observation) => {
            record_repeats(body, &observation);
            Step::Keep(observation)
        }
        Observed::RootUnknown => Step::Restore {
            original: body.original().clone(),
            sent: body.body().clone(),
        },
        Observed::NotARequest => Step::Nothing,
    };
    let started_at = STARTED.remove(&in_flight).unwrap_or_else(Utc::now);
    Some(Pending {
        session: ctx.session_id.to_owned(),
        in_flight,
        step,
        bound: false,
        started_at,
    })
}

fn settle_takes(session: &str, original: &[u8]) {
    if !mike_base::client_takes::has_pending(session) {
        return;
    }
    let Some((_, scanned)) = held_blocks::scan::scan(original) else {
        return;
    };
    mike_base::client_takes::settle(session, &scanned.tail, &scanned.history, Utc::now());
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BindOutcome {
    pub starts_context: bool,
    pub continues: bool,
}

impl Pending {
    pub fn bind(mut self, state: &AppState, captured: RequestId) -> BindOutcome {
        self.bound = true;
        let captured = captured.as_u64();
        if is_fallback(captured) {
            return BindOutcome::default();
        }
        held_blocks::bind(&self.session, self.in_flight, captured);
        let step = std::mem::replace(&mut self.step, Step::Nothing);
        let outcome = outcome_of(&self.session, &step);
        let sighting = started_sighting(&self.session, &step, outcome, (captured, self.started_at));
        let (Some(persist), Ok(session)) = (state.persist().cloned(), self.session.parse::<Uuid>())
        else {
            return outcome;
        };
        match step {
            Step::Keep(observation) => {
                let observation = observation.settled(self.in_flight, captured);
                if let Some(sighting) = sighting {
                    spawn_compaction(persist.clone(), session, sighting);
                }
                spawn_keep(persist, session, captured, observation);
            }
            Step::Restore { original, sent } => {
                spawn_restore(persist, session, captured, original, sent);
            }
            Step::Nothing => {}
        }
        outcome
    }
}

fn outcome_of(session: &str, step: &Step) -> BindOutcome {
    match step {
        Step::Keep(observation) => BindOutcome {
            starts_context: observation
                .summary
                .is_some_and(|summary| current::summary_is_new(session, &summary)),
            continues: observation.continues,
        },
        Step::Restore { .. } => BindOutcome {
            starts_context: false,
            continues: true,
        },
        Step::Nothing => BindOutcome::default(),
    }
}

fn started_sighting(
    session: &str,
    step: &Step,
    outcome: BindOutcome,
    (captured, sighted_at): (u64, DateTime<Utc>),
) -> Option<ProxySighting> {
    let Step::Keep(observation) = step else {
        return None;
    };
    let summary = observation.summary.filter(|_| outcome.starts_context)?;
    current::remember(
        session,
        ContextRow {
            id: 0,
            began_at: sighted_at,
            cause: ContextCause::Compacted,
            summary_sha256: Some(summary.to_vec()),
        },
    );
    Some(ProxySighting {
        summary_sha256: summary,
        root_request_id: i64::try_from(captured).ok()?,
        sighted_at,
    })
}

fn spawn_compaction(persist: PersistHandle, session: Uuid, sighting: ProxySighting) {
    let key = session.to_string();
    let root = crate::store::models::RequestId::from_raw(sighting.root_request_id as u64);
    persist.after_request_row(
        root,
        Box::new(move |persist, root_request_id| {
            Box::pin(async move {
                let sighting = ProxySighting {
                    root_request_id,
                    ..sighting
                };
                match persist.record_proxy_compaction_of(session, sighting).await {
                    Ok(Some(row)) => current::remember(&key, row),
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(session_id = %session, %error, "session context: compaction write failed");
                    }
                }
            })
        }),
    );
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.bound {
            held_blocks::abandon(&self.session, self.in_flight);
            supply_hold::abandon(&self.session, self.in_flight);
        }
    }
}

fn record_repeats(body: &mut StageBody, observation: &Observation) {
    record_kind(body, observation.root, REPEAT, observation.repeats());
    record_kind(body, observation.root, MISSED, observation.missed());
}

fn record_kind<'a>(
    body: &mut StageBody,
    root: RequestRef,
    reason: &str,
    found: impl Iterator<Item = &'a crate::held_blocks::Delivered>,
) {
    let repeats: Vec<serde_json::Value> = found
        .map(|d| {
            json!({
                "source": d.key.source,
                "carrier": d.carrier.as_str(),
                "repeat_of_request_id": d.repeat_of.and_then(RequestRef::captured),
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
        json!({ "root_request_id": root.captured(), "blocks": repeats }),
    );
}

fn spawn_keep(persist: PersistHandle, session: Uuid, captured: u64, observation: Observation) {
    if observation.delivered.is_empty() {
        return;
    }
    tokio::spawn(async move {
        keep(&persist, session, captured, &observation).await;
    });
}

async fn keep(persist: &PersistHandle, session: Uuid, captured: u64, observation: &Observation) {
    if let Err(problem) = write(persist, session, captured, observation).await {
        tracing::warn!(session_id = %session, error = %problem, "held blocks: write failed");
    }
}

async fn write(
    persist: &PersistHandle,
    session: Uuid,
    captured: u64,
    observation: &Observation,
) -> Result<(), String> {
    let root = observation
        .root
        .captured()
        .ok_or("the root request was never captured")?;
    persist
        .record_injected_blocks(session, captured, root, &observation.delivered)
        .await
        .map_err(|error| error.to_string())
}

fn spawn_restore(
    persist: PersistHandle,
    session: Uuid,
    captured: u64,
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
        if let Observed::Recorded(observation) = held_blocks::adopt(&id, captured, &original, &sent)
        {
            keep(&persist, session, captured, &observation).await;
        }
    });
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "held_context_tests.rs"]
mod context_tests;
