use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;

use super::build::session_class::SHORT_PROMPT_CHARS;
use super::{directive_point, probe_point};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::Decider;
use crate::session_state::actors::{self, Inputs, Policy};
use crate::steerer::correction_classifier;
use crate::steerer::fleet::interjection_backfill::{self, Tally};
use crate::store::persistence::PersistError;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::worker_roles::{ModelNeed, Need, RoleSpec};
use crate::worker_state::{Cadence, WorkerSpec};

pub const EVERY: Duration = Duration::from_secs(3600);

pub static ROLE: RoleSpec = RoleSpec {
    name: "dossier_ask_again",
    needs: Need::Models(&[ModelNeed {
        key: "decisions.model",
        tier: None,
    }]),
};

pub const WORKER: WorkerSpec =
    WorkerSpec::new("dossier_ask_again", Cadence::Every(EVERY)).role(&ROLE);

const SESSIONS_READ: i64 = 500;
const SESSIONS_PER_PASS: usize = 100;

#[derive(Debug, Clone, Copy)]
pub struct Hourly {
    due: Instant,
}

impl Hourly {
    pub fn first_at(due: Instant) -> Self {
        Self { due }
    }

    pub fn due(self) -> Instant {
        self.due
    }

    pub fn take_due(&mut self, now: Instant) -> bool {
        let due = self.due <= now;
        if due {
            self.due = now + EVERY;
        }
        due
    }
}

fn answering(env: &DecisionEnv, point: &'static str) -> Option<Decider> {
    env.decider(point).filter(Decider::applies)
}

async fn askable(env: &DecisionEnv, policy: &Policy, sessions: Vec<i64>) -> Vec<i64> {
    let inputs = Inputs::with_cap(actors::cap());
    let screen = actors::screen(env.persist(), policy, inputs, &sessions).await;
    sessions
        .into_iter()
        .filter(|id| screen.acts(*id))
        .take(SESSIONS_PER_PASS)
        .collect()
}

async fn undecided_probes(
    env: &DecisionEnv,
    seen_since: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    if answering(env, probe_point::POINT).is_none() {
        return Ok(Vec::new());
    }
    let short = i32::try_from(SHORT_PROMPT_CHARS).unwrap_or(i32::MAX);
    let sessions = env
        .persist()
        .dossier()
        .sessions_with_an_undecided_probe(seen_since, short, SESSIONS_READ)
        .await?;
    Ok(askable(env, &probe_point::POLICY, sessions).await)
}

async fn undecided_directives(
    env: &DecisionEnv,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    let policy = &directive_point::POLICY;
    if answering(env, directive_point::POINT).is_none() {
        return Ok(Vec::new());
    }
    let sessions = env
        .persist()
        .dossier()
        .sessions_with_an_undecided_directive(
            now - policy.window.unwrap_or(actors::DAY),
            policy.kinds,
            SESSIONS_READ,
        )
        .await?;
    Ok(askable(env, policy, sessions).await)
}

pub async fn undecided_sessions(
    env: &DecisionEnv,
    lookback: chrono::Duration,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    let mut sessions = undecided_probes(env, now - lookback).await?;
    sessions.extend(undecided_directives(env, now).await?);
    let mut seen = HashSet::new();
    sessions.retain(|id| seen.insert(*id));
    Ok(sessions)
}

pub async fn interjection_kinds(
    env: &DecisionEnv,
    now: DateTime<Utc>,
) -> Result<Tally, PersistError> {
    match answering(env, correction_classifier::POINT) {
        Some(decider) => interjection_backfill::fill_missing_kinds(decider, now).await,
        None => Ok(Tally::default()),
    }
}

#[cfg(test)]
#[path = "ask_again_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ask_again_interjection_tests.rs"]
mod interjection_tests;
