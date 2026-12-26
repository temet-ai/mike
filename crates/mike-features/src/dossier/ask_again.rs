use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;

use super::build::session_class::SHORT_PROMPT_CHARS;
use super::{directive_point, probe_point};
use crate::llm::decisions::env::DecisionEnv;
use crate::llm::decisions::point::Decider;
use crate::steerer::correction_classifier;
use crate::steerer::fleet::interjection_backfill::{self, Tally};
use crate::store::persistence::PersistError;
use crate::store::persistence::dossier_repo::DossierPersist as _;

pub const EVERY: Duration = Duration::from_secs(3600);

const SESSIONS_PER_PASS: i64 = 100;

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

pub async fn undecided_sessions(
    env: &DecisionEnv,
    lookback: chrono::Duration,
    now: DateTime<Utc>,
) -> Result<Vec<i64>, PersistError> {
    let dossier = env.persist().dossier();
    let mut sessions = Vec::new();
    if answering(env, probe_point::POINT).is_some() {
        let short = i32::try_from(SHORT_PROMPT_CHARS).unwrap_or(i32::MAX);
        sessions = dossier
            .sessions_with_an_undecided_probe(now - lookback, short, SESSIONS_PER_PASS)
            .await?;
    }
    if answering(env, directive_point::POINT).is_some() {
        let policy = &directive_point::POLICY;
        let window = policy
            .window
            .and_then(|window| chrono::Duration::from_std(window).ok())
            .unwrap_or(lookback);
        let directives = dossier
            .sessions_with_an_undecided_directive(now - window, policy.kinds, SESSIONS_PER_PASS)
            .await?;
        sessions.extend(directives);
    }
    sessions.sort_unstable();
    sessions.dedup();
    Ok(sessions)
}

pub async fn interjection_kinds(
    env: &DecisionEnv,
    now: DateTime<Utc>,
) -> Result<Tally, PersistError> {
    let Some(decider) = answering(env, correction_classifier::POINT) else {
        return Ok(Tally::default());
    };
    interjection_backfill::fill_missing_kinds(env.persist(), &decider, now).await
}

#[cfg(test)]
#[path = "ask_again_tests.rs"]
pub(crate) mod tests;
