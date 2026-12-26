use std::time::{Duration, Instant};

use serde_json::json;
use tokio::time::{MissedTickBehavior, interval};
use uuid::Uuid;

use crate::circuit_breaker::CircuitBreaker;
use crate::llm::decisions::local_answers::LocalAnswer;
use crate::local_judge::LocalAnswerSettings;
use crate::local_judge::ask::{Unavailable, ask, client, may_leave_the_machine, refused_address};
use crate::local_judge::prompt::QUESTION;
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
const FAILURES_PER_TURN: u32 = 3;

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
        let mut asker = Asker::new(http, LocalAnswerSettings::in_force(&state.in_force));
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => {}
            }
            asker.follow(LocalAnswerSettings::in_force(&state.in_force));
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                () = tick(&persist, &record, &mut asker, may_leave_the_machine(&state.in_force)) => {}
            }
        }
    });
}

async fn tick(persist: &PersistHandle, record: &WorkerRecord, asker: &mut Asker, may_leave: bool) {
    if let Err(refusal) = admitted(persist, &asker.settings, may_leave).await {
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
    if asker.breaker.should_skip(Instant::now()) {
        record.skipped(Skip::BreakerOpen);
        return;
    }
    record.started();
    let pass = asker.run_pass(persist).await;
    let ran = Ran::scheduled(pass.stored() == 0, DueReason::Scheduled);
    record.ran_with(pass.result(), ran).await;
}

async fn admitted(
    persist: &PersistHandle,
    settings: &LocalAnswerSettings,
    may_leave: bool,
) -> Result<(), Refusal> {
    let machine = settings.machine.trim();
    if machine.is_empty() {
        return Err(Skip::DisabledSetting.into());
    }
    let named = persist
        .machine_uuid_by_name_or_uuid(machine)
        .await
        .map_err(|error| Refusal::with_detail(Skip::StateUnavailable, error.to_string()))?;
    on_the_named_machine(machine, named, persist.host_machine())?;
    if let Some(reason) = refused_address(&settings.url, may_leave) {
        return Err(Refusal::cannot_serve(reason));
    }
    persist.worker_role_admission(&ROLE, TICK_INTERVAL).await
}

fn on_the_named_machine(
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
struct Pass {
    answered: usize,
    unusable: usize,
    error: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Failing {
    record_id: i64,
    times: u32,
}

struct Asker {
    http: reqwest::Client,
    settings: LocalAnswerSettings,
    breaker: CircuitBreaker,
    failing: Option<Failing>,
}

impl Asker {
    fn new(http: reqwest::Client, settings: LocalAnswerSettings) -> Self {
        Self {
            http,
            settings,
            breaker: CircuitBreaker::new(1, FIRST_COOLDOWN, LONGEST_COOLDOWN),
            failing: None,
        }
    }

    fn follow(&mut self, settings: LocalAnswerSettings) {
        if settings != self.settings {
            *self = Self::new(self.http.clone(), settings);
        }
    }

    async fn run_pass(&mut self, persist: &PersistHandle) -> Pass {
        let mut pass = Pass::default();
        if let Err(error) = self.answer_waiting(persist, &mut pass).await {
            tracing::warn!(%error, "local_answers: the database refused a step");
            pass.error = Some(error.to_string());
        }
        pass
    }

    async fn answer_waiting(
        &mut self,
        persist: &PersistHandle,
        pass: &mut Pass,
    ) -> Result<(), PersistError> {
        let store = crate::llm::decisions::store(persist);
        let model = self.settings.model.clone();
        let waiting = store
            .turns_waiting_for_local_answer(QUESTION, &model, TURNS_PER_TICK)
            .await?;
        for turn in waiting {
            let asked = Instant::now();
            let reply = ask(&self.http, &self.settings, (&turn).into()).await;
            let latency_ms = i32::try_from(asked.elapsed().as_millis()).unwrap_or(i32::MAX);
            self.breaker.record(reply.is_ok(), Instant::now());
            let answer = match reply {
                Ok(answer) => answer,
                Err(error) => {
                    tracing::warn!(%error, record = turn.record_id, "local_answers: no answer");
                    let Some(given_up) = self.given_up(turn.record_id, &error) else {
                        pass.error = Some(error.to_string());
                        return Ok(());
                    };
                    given_up
                }
            };
            store
                .insert_local_answer(turn.record_id, QUESTION, &model, &answer, latency_ms)
                .await?;
            self.failing = None;
            pass.count(&answer);
        }
        Ok(())
    }

    fn given_up(&mut self, record_id: i64, error: &Unavailable) -> Option<LocalAnswer> {
        if !error.may_be_the_turn() {
            return None;
        }
        let before = self
            .failing
            .filter(|failing| failing.record_id == record_id)
            .map_or(0, |failing| failing.times);
        let times = before + 1;
        self.failing = Some(Failing { record_id, times });
        (times >= FAILURES_PER_TURN).then(|| LocalAnswer::Unusable {
            error: format!("failed {times} times in a row: {error}"),
        })
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
