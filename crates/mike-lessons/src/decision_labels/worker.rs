use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

use super::part::LabelSettings;
use super::second_judge::{self, SecondPass};
use crate::lesson_proposer::ProposerSettings;
use crate::llm::model_ref::ModelRef;
use crate::llm::{LlmRole, OpenRouterClient};
use crate::machine_state::Verdict;
use crate::parts::PartSettings as _;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::worker_leases::gate::model_verdict;
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{Cadence, DueReason, Ran, RunResult, WorkerSpec, find_or_open};

pub(super) const TICK_INTERVAL: Duration = Duration::from_secs(3600);

pub static ROLE: RoleSpec = RoleSpec {
    name: "decision_labels",
    needs: Need::None,
};

pub const WORKER: WorkerSpec =
    WorkerSpec::new("decision_labels", Cadence::Every(TICK_INTERVAL)).role(&ROLE);

pub fn spawn_decision_labels(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("decision_labels: no persistence; not spawning");
        return;
    };
    let state = state.clone();
    let shutdown = state.shutdown();
    state.tracker().spawn(async move {
        let record = find_or_open(Some(&persist), WORKER).await;
        let mut ticker = interval(TICK_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => match persist.worker_role_admission(&ROLE, TICK_INTERVAL).await {
                    Err(refusal) => record.refused(refusal),
                    Ok(()) => {
                        record.started();
                        let pass = run_pass(&state, &persist, Utc::now()).await;
                        record.ran_with(pass.result(), Ran::scheduled(!pass.useful(), DueReason::Scheduled)).await;
                    }
                },
            }
        }
    });
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pass {
    pub synced: u64,
    pub second: SecondPass,
    pub errors: Vec<String>,
}

impl Pass {
    fn useful(&self) -> bool {
        self.synced > 0 || self.second.labelled > 0
    }

    fn counts(&self) -> Value {
        json!({
            "labels_synced": self.synced,
            "second_answers": self.second.labelled,
            "second_answers_failed": self.second.failed,
        })
    }

    fn result(&self) -> RunResult {
        RunResult {
            reason: self
                .second
                .refused
                .as_ref()
                .map(|_| "usage_limited".to_owned()),
            counts: self.counts(),
            useful: self.useful(),
            error: (!self.errors.is_empty()).then(|| self.errors.join("; ")),
        }
    }

    fn keep<T: Default>(&mut self, step: &str, done: Result<T, impl std::fmt::Display>) -> T {
        done.unwrap_or_else(|error| {
            tracing::warn!(%error, step, "decision_labels: a step failed");
            self.errors.push(format!("{step}: {error}"));
            T::default()
        })
    }
}

pub async fn run_pass(state: &AppState, persist: &PersistHandle, now: DateTime<Utc>) -> Pass {
    let mut pass = Pass::default();
    let synced = crate::llm::decisions::store(persist).sync_outcomes().await;
    pass.synced = pass.keep("sync", synced);
    if let Some((judge, per_day)) = second_judge(state, persist, now).await {
        let second = second_judge::run(persist, &judge, per_day).await;
        pass.second = pass.keep("second answers", second);
    }
    pass
}

async fn second_judge(
    state: &AppState,
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Option<(OpenRouterClient, i64)> {
    if !state.in_force.toggles().decisions {
        return None;
    }
    let rows = persist.fetch_settings().await.unwrap_or_default();
    let per_day = LabelSettings::of_rows(&rows.into_iter().collect()).second_judge_per_day;
    let model = ProposerSettings::load(persist).await.effective_model;
    if per_day == 0 || !second_judge::is_claude(&model) {
        return None;
    }
    let caps = persist.capabilities().await;
    let verdict = model_verdict(&caps, ROLE.name, &ModelRef::parse(&model), now);
    if let Verdict::No(reason) = verdict {
        tracing::debug!(
            reason,
            "decision_labels: no second answers from this machine"
        );
        return None;
    }
    let config = &state.config().steerer;
    OpenRouterClient::new(
        String::new(),
        model,
        Some(config.openrouter_base_url.clone()),
        Some(Duration::from_secs(config.request_timeout_secs)),
    )
    .ok()
    .map(|client| client.with_attribution(LlmRole::JudgeWorker, state.llm_usage_sink.as_ref()))
    .map(|client| (client, per_day))
}
