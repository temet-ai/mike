use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{Semaphore, SemaphorePermit};

use super::link_state::{self, SIDE_CALL_FALLBACK};
use super::model_ref::{ModelRef, Provider};
use super::openrouter::note_credit_outcome;
use super::provider::local::LOCAL_BUSY;
use super::saved_breaker::{Pause, SavedBreaker};
use super::{LlmError, OpenRouterClient};
use crate::circuit_breaker::CircuitBreaker;
use crate::machine_state::Capabilities;
use crate::state_store::LinkRow;

mod held_error;
mod race;
mod route;

use held_error::most_telling;
use race::race;
pub use route::{CallRoute, SkippedModel};

#[cfg(test)]
#[path = "side_call_tests.rs"]
mod side_call_tests;

const BREAKER_THRESHOLD: u32 = 3;
const BREAKER_BASE_COOLDOWN: Duration = Duration::from_secs(60);
const BREAKER_MAX_COOLDOWN: Duration = Duration::from_secs(900);
const FALLBACK_WINDOW: Duration = Duration::from_secs(3600);
pub const DEFAULT_ESCALATE_AFTER: Duration = Duration::from_secs(15);
pub const DEFAULT_MAX_FALLBACK_CALLS_PER_HOUR: u32 = 68;
pub const DEFAULT_MAX_CLAUDE_CALLS_PER_HOUR: u32 = 20;
const USAGE_LIMIT_MARKERS: [&str; 3] = ["usage limit", "limit reached", "rate_limit"];

struct Link {
    position: usize,
    client: OpenRouterClient,
    provider: Provider,
    breaker: Mutex<SavedBreaker>,
    local_gate: Option<Semaphore>,
}

impl Link {
    fn new(position: usize, client: OpenRouterClient) -> Self {
        let provider = ModelRef::parse(client.model()).provider;
        let breaker = SavedBreaker::new(
            link_state::side_call_key(client.model()),
            CircuitBreaker::new(
                BREAKER_THRESHOLD,
                BREAKER_BASE_COOLDOWN,
                BREAKER_MAX_COOLDOWN,
            ),
        );
        Self {
            position,
            client,
            provider,
            breaker: Mutex::new(breaker),
            local_gate: (provider == Provider::Local).then(|| Semaphore::new(1)),
        }
    }

    fn is_local(&self) -> bool {
        self.provider == Provider::Local
    }

    fn skipped(&self) -> bool {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .should_skip(Instant::now())
    }

    fn pause(&self) -> Option<Pause> {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pause(Instant::now())
    }

    fn succeeded(&self) {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(true, Instant::now());
    }

    fn failed(&self, error: &LlmError, count: impl FnOnce(&mut SavedBreaker, Instant)) {
        let mut breaker = self.breaker.lock().unwrap_or_else(|e| e.into_inner());
        breaker.note_error(&error.to_string());
        count(&mut breaker, Instant::now());
    }

    fn unavailable(&self, missing: &str) -> LlmError {
        LlmError::ProviderUnavailable {
            model: self.client.model().to_owned(),
            provider: self.provider.display_name(),
            missing: missing.to_owned(),
        }
    }
}

fn saved_fallback_calls() -> VecDeque<Instant> {
    link_state::get(SIDE_CALL_FALLBACK)
        .map(|row| {
            row.recent_calls
                .into_iter()
                .filter_map(link_state::instant)
                .collect()
        })
        .unwrap_or_default()
}

fn save_fallback_calls(calls: &VecDeque<Instant>) {
    let row = LinkRow {
        recent_calls: calls.iter().copied().map(link_state::wall).collect(),
        ..LinkRow::default()
    };
    link_state::save(SIDE_CALL_FALLBACK, row);
}

#[derive(Debug, Clone, PartialEq)]
pub struct SideCallOutcome<T> {
    pub value: T,
    pub model: String,
}

type Settled<T> = Result<SideCallOutcome<T>, LlmError>;

pub struct SideCallChain {
    links: Vec<Link>,
    left_out: Vec<SkippedModel>,
    max_fallback_calls_per_hour: u32,
    max_claude_calls_per_hour: u32,
    fallback_calls: Mutex<VecDeque<Instant>>,
    escalate_after: Duration,
}

struct Ask<'a> {
    system: &'a str,
    user: &'a str,
    schema: &'a Value,
}

struct Admission<'a> {
    _permit: Option<SemaphorePermit<'a>>,
}

fn falls_through(error: &LlmError) -> bool {
    match error {
        LlmError::Timeout
        | LlmError::Transport(_)
        | LlmError::Schema(_)
        | LlmError::OutputTruncated { .. }
        | LlmError::ProviderUnavailable { .. }
        | LlmError::CeilingExceeded { .. }
        | LlmError::FallbackAllowanceUsed { .. }
        | LlmError::RateLimited { .. }
        | LlmError::SpendCeilingExceeded { .. }
        | LlmError::UsageLimited { .. }
        | LlmError::AccountRefused { .. }
        | LlmError::PlanLeftToSessions { .. }
        | LlmError::OutOfCredit { .. } => true,
        LlmError::Http { status } => matches!(status, 500..=599 | 401 | 402 | 403 | 404 | 429),
        LlmError::SessionCapReached { .. } => false,
    }
}

fn is_limiter_refusal(error: &LlmError) -> bool {
    matches!(
        error,
        LlmError::CeilingExceeded { .. }
            | LlmError::FallbackAllowanceUsed { .. }
            | LlmError::RateLimited { .. }
            | LlmError::SpendCeilingExceeded { .. }
    )
}

fn is_local_busy(error: &LlmError) -> bool {
    matches!(error, LlmError::ProviderUnavailable { missing, .. } if missing == LOCAL_BUSY)
}

fn is_usage_limit(error: &LlmError) -> bool {
    let text = error.to_string().to_ascii_lowercase();
    USAGE_LIMIT_MARKERS
        .iter()
        .any(|marker| text.contains(marker))
}

fn nothing_available(links: usize, left_out: &[SkippedModel]) -> LlmError {
    let missing = if links > 0 {
        "no other model in the chain to ask".to_owned()
    } else if left_out.is_empty() {
        "the chain has no models".to_owned()
    } else {
        let reasons: Vec<String> = left_out
            .iter()
            .map(|skipped| format!("{}: {}", skipped.model, skipped.reason))
            .collect();
        format!(
            "this machine can run no model in the chain: {}",
            reasons.join("; ")
        )
    };
    LlmError::ProviderUnavailable {
        model: "side-call chain".to_owned(),
        provider: "side call",
        missing,
    }
}

impl SideCallChain {
    pub fn new(clients: Vec<OpenRouterClient>) -> Self {
        Self::with_links(
            clients
                .into_iter()
                .enumerate()
                .map(|(position, client)| Link::new(position, client))
                .collect(),
            Vec::new(),
        )
    }

    fn with_links(links: Vec<Link>, left_out: Vec<SkippedModel>) -> Self {
        Self {
            links,
            left_out,
            max_claude_calls_per_hour: DEFAULT_MAX_CLAUDE_CALLS_PER_HOUR,
            max_fallback_calls_per_hour: DEFAULT_MAX_FALLBACK_CALLS_PER_HOUR,
            fallback_calls: Mutex::new(saved_fallback_calls()),
            escalate_after: DEFAULT_ESCALATE_AFTER,
        }
    }

    pub fn with_max_fallback_calls_per_hour(mut self, max: u32) -> Self {
        self.max_fallback_calls_per_hour = max;
        self
    }

    pub fn with_max_claude_calls_per_hour(mut self, max: u32) -> Self {
        self.max_claude_calls_per_hour = max;
        self
    }

    pub(crate) fn fallback_limit_for(&self, provider: Provider) -> u32 {
        match provider {
            Provider::Claude => self
                .max_claude_calls_per_hour
                .min(self.max_fallback_calls_per_hour),
            _ => self.max_fallback_calls_per_hour,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_escalate_after(mut self, after: Duration) -> Self {
        self.escalate_after = after;
        self
    }

    pub fn from_models(
        models: &[String],
        capabilities: &Capabilities,
        build: impl Fn(&str) -> Option<OpenRouterClient>,
    ) -> Self {
        let mut links = Vec::new();
        let mut left_out = Vec::new();
        for (position, model) in models.iter().enumerate() {
            if let Some(missing) = capabilities.left_out(&ModelRef::parse(model)) {
                tracing::debug!(model = %model, reason = %missing.reason, "side-call chain: this machine cannot run the model; leaving it out");
                left_out.push(SkippedModel::incapable(position, model, missing));
            } else if let Some(client) = build(model) {
                links.push(Link::new(position, client));
            } else {
                left_out.push(SkippedModel::unbuilt(position, model));
            }
        }
        Self::with_links(links, left_out)
    }

    pub fn with_call_context(mut self, context: super::LlmCallContext) -> Self {
        for link in &mut self.links {
            link.client = link.client.with_call_context(context);
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn contexts(&self) -> Vec<super::LlmCallContext> {
        self.links
            .iter()
            .map(|link| link.client.call_context())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    fn take_fallback_call(&self, limit: u32) -> Result<(), LlmError> {
        let now = Instant::now();
        let mut calls = self
            .fallback_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while calls
            .front()
            .is_some_and(|at| now.duration_since(*at) >= FALLBACK_WINDOW)
        {
            calls.pop_front();
        }
        let allowed = limit as usize;
        if calls.len() >= allowed {
            let blocking = calls.get(calls.len() - allowed).or_else(|| calls.back());
            let wait = blocking.map_or(FALLBACK_WINDOW, |at| {
                FALLBACK_WINDOW.saturating_sub(now.duration_since(*at))
            });
            return Err(LlmError::FallbackAllowanceUsed {
                limit,
                wait_secs: wait.as_secs() + 1,
            });
        }
        calls.push_back(now);
        save_fallback_calls(&calls);
        Ok(())
    }

    fn admit<'a>(&'a self, link: &'a Link) -> Result<Admission<'a>, LlmError> {
        if link.skipped() {
            return Err(link.unavailable("paused after failing"));
        }
        if let Some(gate) = &link.local_gate {
            return match gate.try_acquire() {
                Ok(permit) => Ok(Admission {
                    _permit: Some(permit),
                }),
                Err(_) => Err(link.unavailable(LOCAL_BUSY)),
            };
        }
        if link.client.admission_store().is_none() {
            self.take_fallback_call(self.fallback_limit_for(link.provider))?;
        }
        Ok(Admission { _permit: None })
    }

    fn note_failure(link: &Link, error: &LlmError) {
        if is_local_busy(error)
            || is_limiter_refusal(error)
            || matches!(
                error,
                LlmError::OutOfCredit { .. } | LlmError::AccountRefused { .. }
            )
        {
            return;
        }
        crate::machine_state::nudge_after_failure(link.provider, error);
        if link.provider == Provider::Claude && is_usage_limit(error) {
            link.failed(error, SavedBreaker::trip_for_max_cooldown);
            return;
        }
        if link.is_local() && matches!(error, LlmError::Timeout) {
            link.failed(error, SavedBreaker::trip);
            return;
        }
        link.failed(error, |breaker, now| breaker.record(false, now));
    }

    pub async fn verdict<T: DeserializeOwned>(
        &self,
        system: &str,
        user: &str,
        schema: Value,
    ) -> Result<SideCallOutcome<T>, LlmError> {
        let ask = Ask {
            system,
            user,
            schema: &schema,
        };
        match self.links.first().filter(|link| link.is_local()) {
            Some(local) => self.local_first(local, &ask).await,
            None => self.in_order(0, None, &ask).await,
        }
    }

    async fn local_first<T: DeserializeOwned>(
        &self,
        local: &Link,
        ask: &Ask<'_>,
    ) -> Result<SideCallOutcome<T>, LlmError> {
        let mut attempt = std::pin::pin!(self.attempt::<T>(local, ask));
        match tokio::time::timeout(self.escalate_after, &mut attempt).await {
            Ok(settled) => self.after_local(settled, ask).await,
            Err(_) => {
                tracing::info!(
                    model = local.client.model(),
                    after_secs = self.escalate_after.as_secs(),
                    "side call: local model is slow, asking the next one too"
                );
                race(local, attempt, self.in_order(1, None, ask)).await
            }
        }
    }

    async fn after_local<T: DeserializeOwned>(
        &self,
        settled: Settled<T>,
        ask: &Ask<'_>,
    ) -> Settled<T> {
        match settled {
            Err(error) if falls_through(&error) => self.in_order(1, Some(error), ask).await,
            settled => settled,
        }
    }

    async fn in_order<T: DeserializeOwned>(
        &self,
        start: usize,
        mut held: Option<LlmError>,
        ask: &Ask<'_>,
    ) -> Settled<T> {
        for link in self.links.iter().skip(start) {
            let error = match self.attempt::<T>(link, ask).await {
                Ok(outcome) => return Ok(outcome),
                Err(error) => error,
            };
            let last = !falls_through(&error);
            let telling = most_telling(held.take(), error);
            if last {
                return Err(telling);
            }
            held = Some(telling);
        }
        Err(held.unwrap_or_else(|| nothing_available(self.links.len(), &self.left_out)))
    }

    async fn attempt<T: DeserializeOwned>(&self, link: &Link, ask: &Ask<'_>) -> Settled<T> {
        let _admission = self.admit(link)?;
        let client = if link.is_local() {
            link.client.clone()
        } else {
            link.client
                .with_fallback_limit(self.fallback_limit_for(link.provider))
        };
        let result = client
            .attempt_verdict::<T>(ask.system, ask.user, ask.schema)
            .await;
        note_credit_outcome(link.provider, &link.client.credit_scope(), &result);
        match result {
            Ok((value, _usage)) => {
                link.succeeded();
                Ok(SideCallOutcome {
                    value,
                    model: link.client.model().to_owned(),
                })
            }
            Err(error) => {
                if falls_through(&error) {
                    Self::note_failure(link, &error);
                    tracing::warn!(
                        model = link.client.model(),
                        local = link.is_local(),
                        error = %error,
                        "side call: model failed, trying the next one"
                    );
                }
                Err(error)
            }
        }
    }
}
