use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::ask::{Unavailable, ask, client, may_leave_the_machine, refused_address};
use super::prompt::{QUESTION, Texts};
use super::settings::LocalAnswerSettings;
use crate::circuit_breaker::CircuitBreaker;
use crate::llm::decisions::local_answers::LocalAnswer;
use crate::mike_state::InForce;
use crate::parts::PartSettings as _;
use crate::store::persistence::PersistHandle;

const ANSWER_WITHIN: Duration = Duration::from_secs(10);
const FAILURES_IN_A_ROW: u32 = 2;
const FIRST_COOLDOWN: Duration = Duration::from_secs(60);
const LONGEST_COOLDOWN: Duration = Duration::from_secs(10 * 60);

static HTTP: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| match client() {
    Ok(http) => Some(http),
    Err(error) => {
        tracing::error!(%error, "local judge: no HTTP client; the turn judge decides every turn");
        None
    }
});

static BREAKER: Mutex<Option<Guard>> = Mutex::new(None);

struct Guard {
    settings: LocalAnswerSettings,
    breaker: CircuitBreaker,
}

impl Guard {
    fn new(settings: &LocalAnswerSettings) -> Self {
        Self {
            settings: settings.clone(),
            breaker: CircuitBreaker::new(FAILURES_IN_A_ROW, FIRST_COOLDOWN, LONGEST_COOLDOWN),
        }
    }
}

fn with_breaker<T>(
    settings: &LocalAnswerSettings,
    act: impl FnOnce(&mut CircuitBreaker) -> T,
) -> T {
    let mut held = BREAKER.lock().unwrap_or_else(PoisonError::into_inner);
    if held
        .as_ref()
        .is_some_and(|guard| guard.settings != *settings)
    {
        *held = None;
    }
    act(&mut held.get_or_insert_with(|| Guard::new(settings)).breaker)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub model: String,
    pub answer: LocalAnswer,
    pub latency_ms: i32,
}

impl Said {
    pub fn probability(&self) -> Option<f64> {
        match self.answer {
            LocalAnswer::Said { probability, .. } => Some(probability),
            LocalAnswer::Unusable { .. } => None,
        }
    }

    pub async fn store(&self, persist: &PersistHandle, record_id: i64) {
        let stored = crate::llm::decisions::store(persist)
            .insert_local_answer(
                record_id,
                QUESTION,
                &self.model,
                &self.answer,
                self.latency_ms,
            )
            .await;
        if let Err(error) = stored {
            tracing::warn!(%error, record = record_id, "local judge: its answer was not stored");
        }
    }
}

#[derive(Debug, Clone)]
pub struct LocalJudge {
    http: reqwest::Client,
    settings: LocalAnswerSettings,
    answer_within: Duration,
}

impl LocalJudge {
    pub fn deciding(in_force: &InForce) -> Option<Self> {
        let settings = LocalAnswerSettings::in_force(in_force);
        if !settings.decides_corrections() {
            return None;
        }
        if let Some(reason) = refused_address(&settings.url, may_leave_the_machine(in_force)) {
            tracing::warn!(reason, "local judge: not asked; the turn judge decides");
            return None;
        }
        Self::over(settings, ANSWER_WITHIN)
    }

    pub fn over(settings: LocalAnswerSettings, answer_within: Duration) -> Option<Self> {
        Some(Self {
            http: HTTP.clone()?,
            settings,
            answer_within,
        })
    }

    pub async fn corrected(&self, turn: Texts<'_>) -> Option<Said> {
        if with_breaker(&self.settings, |b| b.should_skip(Instant::now())) {
            return None;
        }
        let asked = Instant::now();
        let reply =
            tokio::time::timeout(self.answer_within, ask(&self.http, &self.settings, turn)).await;
        let latency_ms = i32::try_from(asked.elapsed().as_millis()).unwrap_or(i32::MAX);
        with_breaker(&self.settings, |b| {
            b.record(matches!(reply, Ok(Ok(_))), Instant::now());
        });
        match reply {
            Ok(Ok(answer)) => Some(Said {
                model: self.settings.model.clone(),
                answer,
                latency_ms,
            }),
            Ok(Err(error)) => {
                log_no_answer(&error);
                None
            }
            Err(_) => {
                tracing::warn!(
                    latency_ms,
                    "local judge: no answer in time; the turn judge decides"
                );
                None
            }
        }
    }
}

fn log_no_answer(error: &Unavailable) {
    tracing::warn!(%error, "local judge: no answer; the turn judge decides");
}
