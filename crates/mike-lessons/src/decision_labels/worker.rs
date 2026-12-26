use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval};

use super::learning::{LearningPass, Studied, Which, learn};
use super::part::LabelSettings;
use super::second_judge::{self, SecondPass};
use crate::change_feed::{ChangeFeed, Generation};
use crate::llm::OpenRouterClient;
use crate::llm::decisions::trace::{self, CatchUp};
use crate::parts::PartSettings as _;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{Cadence, DueReason, Ran, RunResult, WorkerSpec, find_or_open};

pub(super) const TICK_INTERVAL: Duration = Duration::from_secs(3600);

const NEW_EXAMPLES: [RowChangedTable; 1] = [RowChangedTable::LearningExamples];
const MORE_MAY_FOLLOW: Duration = Duration::from_secs(60);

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
        let mut studied = Studied::default();
        let mut since = state.change_feed.generation();
        loop {
            let which = tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => Which::Every,
                () = new_examples(&state.change_feed, since) => Which::WithNewExamples,
            };
            since = state.change_feed.generation();
            if let Err(refusal) = persist.worker_role_admission(&ROLE, TICK_INTERVAL).await {
                record.refused(refusal);
                continue;
            }
            record.started();
            let mut pass = match which {
                Which::Every => run_pass(&state, &persist, Utc::now()).await,
                Which::WithNewExamples => Pass::default(),
            };
            learning_pass(&state, &persist, which, &mut studied, &mut pass).await;
            let empty = !pass.useful();
            let ran = match which {
                Which::Every => Ran::scheduled(empty, DueReason::Scheduled),
                Which::WithNewExamples => Ran::event(empty),
            };
            record.ran_with(pass.result(), ran).await;
        }
    });
}

async fn new_examples(feed: &ChangeFeed, since: Generation) {
    while !feed.changed_since(&NEW_EXAMPLES, since) {
        feed.wait_for_change(&NEW_EXAMPLES, since, TICK_INTERVAL)
            .await;
    }
    tokio::time::sleep(MORE_MAY_FOLLOW).await;
}

pub async fn learning_pass(
    state: &AppState,
    persist: &PersistHandle,
    which: Which,
    studied: &mut Studied,
    pass: &mut Pass,
) {
    if !LabelSettings::in_force(&state.in_force).fitted_models {
        return;
    }
    if !pass.leave_out_texts(persist).await {
        return;
    }
    if which == Which::Every {
        studied.collected = super::sources::collect(persist).await;
        pass.errors.extend_from_slice(studied.collected.errors());
    }
    let overlay = state.in_force.settings();
    let decisions_are_on = state.in_force.toggles().decisions;
    let learnt = learn(persist, &overlay, decisions_are_on, which, studied).await;
    pass.learning = pass.keep("learning", learnt);
    pass.errors.append(&mut pass.learning.errors);
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pass {
    pub synced: u64,
    pub texts_withdrawn: i64,
    pub captured: CatchUp,
    pub second: SecondPass,
    pub learning: LearningPass,
    pub errors: Vec<String>,
}

impl Pass {
    fn useful(&self) -> bool {
        self.synced > 0
            || self.texts_withdrawn > 0
            || self.second.labelled > 0
            || self.captured.useful()
            || self.learning.is_useful()
    }

    fn counts(&self) -> Value {
        json!({
            "labels_synced": self.synced,
            "texts_withdrawn": self.texts_withdrawn,
            "deliveries_confirmed": self.captured.deliveries,
            "lesson_outcomes_seen": self.captured.lessons_observed,
            "older_decisions_kept": self.captured.older.added,
            "older_decisions_left_out": self.captured.older.left_out,
            "second_answers": self.second.labelled,
            "second_answers_failed": self.second.failed,
            "learning": self.learning.counts(),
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

    async fn leave_out_texts(&mut self, persist: &PersistHandle) -> bool {
        let before = self.errors.len();
        let withdrawn = trace::withdraw_texts(persist).await;
        self.texts_withdrawn += self.keep("texts of turns that are left out", withdrawn);
        self.errors.len() == before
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
    let may_send_texts = pass.leave_out_texts(persist).await;
    let synced = crate::llm::decisions::store(persist).sync_outcomes().await;
    pass.synced = pass.keep("sync", synced);
    let captured = trace::catch_up(persist).await;
    pass.captured = pass.keep("decision capture", captured);
    if let Some((judge, per_day)) = second_judge(state, persist, now).await
        && may_send_texts
    {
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
    if per_day == 0 {
        return None;
    }
    let sink = state.llm_usage_sink.as_ref();
    match second_judge::client(persist, &state.config().steerer, sink, now).await {
        Ok(client) => Some((client, per_day)),
        Err(reason) => {
            tracing::debug!(reason, "decision_labels: no second answers");
            None
        }
    }
}
