use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use tokio::sync::Semaphore;
use tokio::time::Instant;
use uuid::Uuid;

use crate::lesson_cache::fit_cost::{FitCost, Tried};
use crate::metrics::time_db;
use crate::observability::spans::spawn_tracked;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;

static WRITES: Semaphore = Semaphore::const_new(128);

pub(super) struct Trace<'a> {
    state: &'a AppState,
    started: Instant,
    phase: &'static str,
    event: Event,
    cost: Arc<FitCost>,
}

struct Event {
    request: Uuid,
    client: &'static str,
    session: Option<Uuid>,
    budget_ms: i32,
    outcome: &'static str,
    reason: Option<&'static str>,
    selected: i32,
    at_step: bool,
    elapsed: i64,
    phases: BTreeMap<&'static str, i64>,
    fit: Option<Tried>,
}

impl<'a> Trace<'a> {
    pub fn new(state: &'a AppState, request: Uuid, client: &'static str, budget: Duration) -> Self {
        Self {
            state,
            started: Instant::now(),
            phase: "admission",
            event: Event {
                request,
                client,
                session: None,
                budget_ms: i32::try_from(budget.as_millis()).unwrap_or_default(),
                outcome: "cancelled",
                reason: None,
                selected: 0,
                at_step: false,
                elapsed: 0,
                phases: BTreeMap::new(),
                fit: None,
            },
            cost: Arc::default(),
        }
    }

    pub fn fit_cost(&self) -> Arc<FitCost> {
        Arc::clone(&self.cost)
    }

    pub fn session(&mut self, id: Uuid) {
        self.event.session = Some(id);
    }

    fn end_phase(&mut self) {
        let elapsed = i64::try_from(self.started.elapsed().as_micros()).unwrap_or(i64::MAX);
        *self.event.phases.entry(self.phase).or_default() += elapsed - self.event.elapsed;
        self.event.elapsed = elapsed;
    }

    pub fn phase(&mut self, phase: &'static str) {
        self.end_phase();
        self.phase = phase;
    }

    pub fn at_step(&mut self) {
        self.event.at_step = true;
    }

    pub fn finish(&mut self, outcome: &'static str) {
        self.event.outcome = outcome;
    }

    pub fn selected(&mut self, reason: &'static str, selected: usize) {
        self.event.reason = Some(reason);
        self.event.selected = i32::try_from(selected).unwrap_or(i32::MAX);
    }
}

impl Drop for Trace<'_> {
    fn drop(&mut self) {
        self.end_phase();
        self.event.fit = self.cost.read();
        let e = &self.event;
        tracing::debug!(request_id = %e.request, client = e.client, outcome = e.outcome,
            server_us = e.elapsed, phases_us = ?e.phases, "lesson prompt completed");
        let Some(persist) = self.state.persist.clone() else {
            return;
        };
        let Ok(permit) = WRITES.try_acquire() else {
            tracing::warn!(request_id = %e.request, "lesson timing writer saturated");
            metrics::counter!("lesson_prompt_timings_lost_total").increment(1);
            return;
        };
        let phase = self.phase;
        let event = Event {
            phases: std::mem::take(&mut self.event.phases),
            ..self.event
        };
        spawn_tracked(&self.state.tracker, async move {
            let _permit = permit;
            let started = Instant::now();
            let saved = time_db("lesson_prompt_timing", event.write(&persist, phase)).await;
            tracing::debug!(request_id = %event.request, write_us = started.elapsed().as_micros(),
                saved = saved.is_ok(), "lesson prompt trace persistence");
            if let Err(error) = saved {
                tracing::warn!(request_id = %event.request, %error, "lesson timing not saved");
                metrics::counter!("lesson_prompt_timings_lost_total").increment(1);
            }
        });
    }
}

impl Event {
    async fn write(&self, persist: &PersistHandle, phase: &str) -> Result<(), sqlx::Error> {
        let updated = sqlx::query(
            "INSERT INTO decisions.lesson_prompt_timings AS t
                 (request_id, session_uuid, machine_uuid, client, server_outcome, server_us,
                  budget_ms, phases_us, last_phase, reason, selected, at_step, fit_tried, fit_us,
                  fit_settles)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)
             ON CONFLICT (request_id) DO UPDATE SET
                  session_uuid = coalesce(excluded.session_uuid,t.session_uuid),
                  machine_uuid = excluded.machine_uuid, server_outcome = excluded.server_outcome,
                  server_us = excluded.server_us, budget_ms = excluded.budget_ms,
                  phases_us = excluded.phases_us, last_phase = excluded.last_phase,
                  reason = excluded.reason, selected = excluded.selected,
                  at_step = excluded.at_step, fit_tried = excluded.fit_tried,
                  fit_us = excluded.fit_us, fit_settles = excluded.fit_settles
             WHERE t.server_outcome IS NULL AND t.client = excluded.client
             AND (excluded.session_uuid IS NULL OR t.session_uuid = excluded.session_uuid)",
        )
        .bind(self.request)
        .bind(self.session)
        .bind(persist.host_machine())
        .bind(self.client)
        .bind(self.outcome)
        .bind(self.elapsed)
        .bind(self.budget_ms)
        .bind(sqlx::types::Json(&self.phases))
        .bind(phase)
        .bind(self.reason)
        .bind(self.selected)
        .bind(self.at_step)
        .bind(self.fit.map(|tried| tried.fit))
        .bind(self.fit.map(|tried| tried.micros))
        .bind(self.fit.map(|tried| tried.settles))
        .execute(persist.pool())
        .await?;
        if updated.rows_affected() == 0 {
            tracing::warn!(request_id = %self.request, "lesson timing request id reused");
        }
        Ok(())
    }
}

const PROMPT_WAITS_MS: i32 = 2_500;

#[derive(Deserialize)]
pub(super) struct Receipt {
    request_id: Uuid,
    session: Uuid,
    client: String,
    machine: String,
    elapsed_ms: i32,
    prompt_ms: i32,
    outcome: String,
    offered: i32,
}

impl Receipt {
    fn valid(&self) -> bool {
        matches!(self.client.as_str(), "tether" | "mod")
            && (1..=255).contains(&self.machine.len())
            && self
                .machine
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            && self.elapsed_ms >= 0
            && self.prompt_ms >= self.elapsed_ms
            && self.offered >= 0
            && (self.offered == 0 || (self.outcome == "ok" && self.prompt_ms <= PROMPT_WAITS_MS))
            && matches!(
                self.outcome.as_str(),
                "ok" | "busy"
                    | "deadline"
                    | "timeout"
                    | "transport"
                    | "http"
                    | "decode"
                    | "cancelled"
                    | "late"
            )
    }

    async fn write(&self, persist: &PersistHandle) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO decisions.lesson_prompt_timings AS t
                 (request_id,session_uuid,client,client_host,received_at,
                  client_outcome,elapsed_ms,prompt_ms,offered)
             VALUES ($1,$2,$3,$4,clock_timestamp(),$5,$6,$7,$8)
             ON CONFLICT (request_id) DO UPDATE SET
                  session_uuid = excluded.session_uuid, client_host = excluded.client_host,
                  received_at = excluded.received_at, client_outcome = excluded.client_outcome,
                  elapsed_ms = excluded.elapsed_ms, prompt_ms = excluded.prompt_ms,
                  offered = excluded.offered
             WHERE t.received_at IS NULL AND t.client = excluded.client
               AND (t.session_uuid IS NULL OR t.session_uuid = excluded.session_uuid)",
        )
        .bind(self.request_id)
        .bind(self.session)
        .bind(&self.client)
        .bind(&self.machine)
        .bind(&self.outcome)
        .bind(self.elapsed_ms)
        .bind(self.prompt_ms)
        .bind(self.offered)
        .execute(persist.pool())
        .await?;
        Ok(())
    }
}

pub(super) async fn post_timing(
    State(state): State<AppState>,
    Json(receipt): Json<Receipt>,
) -> StatusCode {
    if !receipt.valid() {
        return StatusCode::BAD_REQUEST;
    }
    let Some(persist) = state.persist() else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    match time_db("lesson_prompt_receipt", receipt.write(persist)).await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(error) => {
            tracing::warn!(request_id = %receipt.request_id, %error, "client lesson timing not saved");
            StatusCode::SERVICE_UNAVAILABLE
        }
    }
}

#[cfg(test)]
#[path = "timing_tests.rs"]
mod tests;
