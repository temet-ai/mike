use std::time::{Duration, Instant};

use serde_json::json;
use tokio::time::{MissedTickBehavior, interval};
use uuid::Uuid;

use super::ask::{ask, client, refused_address};
use super::part::LocalAnswerSettings;
use super::prompt::QUESTION;
use crate::circuit_breaker::CircuitBreaker;
use crate::llm::decisions::local_answers::LocalAnswer;
use crate::parts::PartSettings as _;
use crate::state::AppState;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{
    Cadence, DueReason, Ran, Refusal, RunResult, Skip, WorkerRecord, WorkerSpec, find_or_open,
};

const TICK_INTERVAL: Duration = Duration::from_secs(60);
const TURNS_PER_TICK: i64 = 40;
const FIRST_COOLDOWN: Duration = Duration::from_secs(120);
const LONGEST_COOLDOWN: Duration = Duration::from_secs(30 * 60);

pub static ROLE: RoleSpec = RoleSpec {
    name: "local_answers",
    needs: Need::None,
};

pub const WORKER: WorkerSpec =
    WorkerSpec::new("local_answers", Cadence::Every(TICK_INTERVAL)).role(&ROLE);

pub fn spawn_local_answers(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("local_answers: no persistence; not spawning");
        return;
    };
    let http = match client() {
        Ok(http) => http,
        Err(error) => {
            tracing::error!(%error, "local_answers: no HTTP client; not spawning");
            return;
        }
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        let record = find_or_open(Some(&persist), WORKER).await;
        let mut breaker = breaker();
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => {}
            }
            let settings = LocalAnswerSettings::in_force(&state.in_force);
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                () = tick(&persist, &record, &http, &settings, &mut breaker) => {}
            }
        }
    });
}

pub(super) fn breaker() -> CircuitBreaker {
    CircuitBreaker::new(1, FIRST_COOLDOWN, LONGEST_COOLDOWN)
}

async fn tick(
    persist: &PersistHandle,
    record: &WorkerRecord,
    http: &reqwest::Client,
    settings: &LocalAnswerSettings,
    breaker: &mut CircuitBreaker,
) {
    if let Err(refusal) = admitted(persist, settings).await {
        if refusal.skip != Skip::DisabledSetting && record.last_refusal().as_ref() != Some(&refusal)
        {
            tracing::warn!(
                reason = refusal.in_words(),
                "local_answers: not asking the local model"
            );
        }
        record.refused(refusal);
        return;
    }
    if breaker.should_skip(Instant::now()) {
        record.skipped(Skip::BreakerOpen);
        return;
    }
    record.started();
    let pass = run_pass(persist, http, settings, breaker).await;
    let ran = Ran::scheduled(pass.stored() == 0, DueReason::Scheduled);
    record.ran_with(pass.result(), ran).await;
}

async fn admitted(persist: &PersistHandle, settings: &LocalAnswerSettings) -> Result<(), Refusal> {
    let machine = settings.machine.trim();
    if machine.is_empty() {
        return Err(Skip::DisabledSetting.into());
    }
    let named = persist
        .machine_uuid_by_name_or_uuid(machine)
        .await
        .map_err(|error| Refusal::with_detail(Skip::StateUnavailable, error.to_string()))?;
    on_the_named_machine(machine, named, persist.host_machine())?;
    if let Some(reason) = refused_address(&settings.url) {
        return Err(Refusal::cannot_serve(reason));
    }
    persist.worker_role_admission(&ROLE, TICK_INTERVAL).await
}

pub(super) fn on_the_named_machine(
    machine: &str,
    named: Option<Uuid>,
    here: Option<Uuid>,
) -> Result<(), Refusal> {
    match (named, here) {
        (_, None) => Err(Skip::NoHostMachine.into()),
        (None, _) => Err(Refusal::cannot_serve(format!(
            "local_answers.machine names {machine}, and no machine has that name"
        ))),
        (Some(named), Some(here)) if named != here => Err(Refusal::with_detail(
            Skip::DisabledSetting,
            format!("the local model runs on {machine}"),
        )),
        (Some(_), Some(_)) => Ok(()),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Pass {
    pub answered: usize,
    pub unusable: usize,
    pub error: Option<String>,
}

impl Pass {
    fn stored(&self) -> usize {
        self.answered + self.unusable
    }

    fn count(&mut self, answer: &LocalAnswer) {
        match answer {
            LocalAnswer::Said { .. } => self.answered += 1,
            LocalAnswer::Unusable { .. } => self.unusable += 1,
        }
    }

    fn result(&self) -> RunResult {
        RunResult {
            reason: None,
            counts: json!({ "answered": self.answered, "unusable_replies": self.unusable }),
            useful: self.answered > 0,
            error: self.error.clone(),
        }
    }
}

pub(super) async fn run_pass(
    persist: &PersistHandle,
    http: &reqwest::Client,
    settings: &LocalAnswerSettings,
    breaker: &mut CircuitBreaker,
) -> Pass {
    let mut pass = Pass::default();
    if let Err(error) = answer_waiting(persist, http, settings, breaker, &mut pass).await {
        tracing::warn!(%error, "local_answers: the database refused a step");
        pass.error = Some(error.to_string());
    }
    pass
}

async fn answer_waiting(
    persist: &PersistHandle,
    http: &reqwest::Client,
    settings: &LocalAnswerSettings,
    breaker: &mut CircuitBreaker,
    pass: &mut Pass,
) -> Result<(), PersistError> {
    let store = crate::llm::decisions::store(persist);
    let model = settings.model.as_str();
    let waiting = store
        .turns_waiting_for_local_answer(QUESTION, model, TURNS_PER_TICK)
        .await?;
    for turn in waiting {
        let asked = ask(http, settings, &turn).await;
        breaker.record(asked.is_ok(), Instant::now());
        let timed = match asked {
            Ok(timed) => timed,
            Err(error) => {
                tracing::warn!(%error, "local_answers: no answer; trying again later");
                pass.error = Some(error.to_string());
                return Ok(());
            }
        };
        store
            .insert_local_answer(
                turn.record_id,
                QUESTION,
                model,
                &timed.answer,
                timed.latency_ms,
            )
            .await?;
        pass.count(&timed.answer);
    }
    Ok(())
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
