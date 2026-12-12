use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{Semaphore, SemaphorePermit};

use super::link_state::{self, SIDE_CALL_FALLBACK};
use super::model_ref::{ModelRef, Provider};
use super::openrouter::note_credit_outcome;
use super::provider::local::LOCAL_BUSY;
use super::saved_breaker::SavedBreaker;
use super::{LlmError, OpenRouterClient};
use crate::circuit_breaker::CircuitBreaker;
use crate::machine_state::{Capabilities, Verdict};
use crate::state_store::LinkRow;

#[cfg(test)]
#[path = "side_call_tests.rs"]
mod side_call_tests;

const BREAKER_THRESHOLD: u32 = 3;
const BREAKER_BASE_COOLDOWN: Duration = Duration::from_secs(60);
const BREAKER_MAX_COOLDOWN: Duration = Duration::from_secs(900);
const FALLBACK_WINDOW: Duration = Duration::from_secs(3600);
pub const DEFAULT_ESCALATE_AFTER: Duration = Duration::from_secs(15);
pub const DEFAULT_MAX_FALLBACK_CALLS_PER_HOUR: u32 = 20;
const USAGE_LIMIT_MARKERS: [&str; 3] = ["usage limit", "limit reached", "rate_limit"];

struct Link {
    client: OpenRouterClient,
    provider: Provider,
    breaker: Mutex<SavedBreaker>,
    local_gate: Option<Semaphore>,
}

impl Link {
    fn new(client: OpenRouterClient) -> Self {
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

    fn record(&self, succeeded: bool) {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(succeeded, Instant::now());
    }

    fn trip(&self) {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trip(Instant::now());
    }

    fn trip_for_max_cooldown(&self) {
        self.breaker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trip_for_max_cooldown(Instant::now());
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

pub struct SideCallChain {
    links: Vec<Link>,
    left_out: Vec<String>,
    max_fallback_calls_per_hour: u32,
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
        | LlmError::RateLimited { .. }
        | LlmError::SpendCeilingExceeded { .. }
        | LlmError::UsageLimited { .. }
        | LlmError::OutOfCredit { .. } => true,
        LlmError::Http { status } => matches!(status, 500..=599 | 401 | 402 | 403 | 404 | 429),
        LlmError::SessionCapReached { .. } => false,
    }
}

fn is_limiter_refusal(error: &LlmError) -> bool {
    matches!(
        error,
        LlmError::CeilingExceeded { .. }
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

fn nothing_available(links: usize, left_out: &[String]) -> LlmError {
    let missing = if links == 0 && !left_out.is_empty() {
        format!(
            "this machine can run no model in the chain: {}",
            left_out.join("; ")
        )
    } else if links == 0 {
        "no model in the chain could be built".to_owned()
    } else {
        format!(
            "all {links} models in the chain are cooling down, busy or over the hourly fallback cap"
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
        Self {
            links: clients.into_iter().map(Link::new).collect(),
            left_out: Vec::new(),
            max_fallback_calls_per_hour: DEFAULT_MAX_FALLBACK_CALLS_PER_HOUR,
            fallback_calls: Mutex::new(saved_fallback_calls()),
            escalate_after: DEFAULT_ESCALATE_AFTER,
        }
    }

    pub fn with_max_fallback_calls_per_hour(mut self, max: u32) -> Self {
        self.max_fallback_calls_per_hour = max;
        self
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
        let mut left_out = Vec::new();
        let clients = models
            .iter()
            .filter(|model| match capabilities.can_run_stored(model) {
                Verdict::No(reason) => {
                    tracing::debug!(model = %model, %reason, "side-call chain: this machine cannot run the model; leaving it out");
                    left_out.push(format!("{model}: {reason}"));
                    false
                }
                _ => true,
            })
            .filter_map(|model| build(model))
            .collect();
        let mut chain = Self::new(clients);
        chain.left_out = left_out;
        chain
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

    pub fn left_out(&self) -> &[String] {
        &self.left_out
    }

    pub fn len(&self) -> usize {
        self.links.len()
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
    }

    fn within_fallback_cap(&self) -> bool {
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
        if calls.len() >= self.max_fallback_calls_per_hour as usize {
            return false;
        }
        calls.push_back(now);
        save_fallback_calls(&calls);
        true
    }

    fn admit<'a>(&'a self, link: &'a Link) -> Option<Admission<'a>> {
        if link.skipped() {
            return None;
        }
        if let Some(gate) = &link.local_gate {
            return gate.try_acquire().ok().map(|permit| Admission {
                _permit: Some(permit),
            });
        }
        (link.client.admission_store().is_some() || self.within_fallback_cap())
            .then_some(Admission { _permit: None })
    }

    fn note_failure(link: &Link, error: &LlmError) {
        if is_local_busy(error)
            || is_limiter_refusal(error)
            || matches!(error, LlmError::OutOfCredit { .. })
        {
            return;
        }
        crate::machine_state::nudge_after_failure(link.provider, error);
        if link.provider == Provider::Claude && is_usage_limit(error) {
            link.trip_for_max_cooldown();
            return;
        }
        if link.is_local() && matches!(error, LlmError::Timeout) {
            link.trip();
            return;
        }
        link.record(false);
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
            None => self.in_order(0, &ask).await,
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
            Err(_) => self.race(local, attempt, ask).await,
        }
    }

    async fn after_local<T: DeserializeOwned>(
        &self,
        settled: Option<Result<SideCallOutcome<T>, LlmError>>,
        ask: &Ask<'_>,
    ) -> Result<SideCallOutcome<T>, LlmError> {
        match settled {
            Some(Ok(outcome)) => Ok(outcome),
            Some(Err(error)) if !falls_through(&error) => Err(error),
            _ => self.in_order(1, ask).await,
        }
    }

    async fn race<T: DeserializeOwned, F>(
        &self,
        local: &Link,
        mut attempt: Pin<&mut F>,
        ask: &Ask<'_>,
    ) -> Result<SideCallOutcome<T>, LlmError>
    where
        F: Future<Output = Option<Result<SideCallOutcome<T>, LlmError>>>,
    {
        tracing::info!(
            model = local.client.model(),
            after_secs = self.escalate_after.as_secs(),
            "side call: local model is slow, asking the next one too"
        );
        let mut escalated = std::pin::pin!(self.in_order::<T>(1, ask));
        tokio::select! {
            settled = &mut attempt => match settled {
                Some(Ok(outcome)) => Ok(outcome),
                _ => escalated.await,
            },
            answered = &mut escalated => Self::fallback_answered(local, answered, attempt).await,
        }
    }

    async fn fallback_answered<T, F>(
        local: &Link,
        answered: Result<SideCallOutcome<T>, LlmError>,
        attempt: Pin<&mut F>,
    ) -> Result<SideCallOutcome<T>, LlmError>
    where
        F: Future<Output = Option<Result<SideCallOutcome<T>, LlmError>>>,
    {
        if answered.is_ok() {
            Self::note_failure(local, &LlmError::Timeout);
            return answered;
        }
        match attempt.await {
            Some(Ok(outcome)) => Ok(outcome),
            _ => answered,
        }
    }

    async fn in_order<T: DeserializeOwned>(
        &self,
        start: usize,
        ask: &Ask<'_>,
    ) -> Result<SideCallOutcome<T>, LlmError> {
        let mut last_error = None;
        for link in self.links.iter().skip(start) {
            match self.attempt::<T>(link, ask).await {
                None => {}
                Some(Ok(outcome)) => return Ok(outcome),
                Some(Err(error)) if falls_through(&error) => last_error = Some(error),
                Some(Err(error)) => return Err(error),
            }
        }
        Err(last_error.unwrap_or_else(|| nothing_available(self.links.len(), &self.left_out)))
    }

    async fn attempt<T: DeserializeOwned>(
        &self,
        link: &Link,
        ask: &Ask<'_>,
    ) -> Option<Result<SideCallOutcome<T>, LlmError>> {
        let _admission = self.admit(link)?;
        let client = if link.is_local() {
            link.client.clone()
        } else {
            link.client
                .with_fallback_limit(self.max_fallback_calls_per_hour)
        };
        let result = client
            .attempt_verdict::<T>(ask.system, ask.user, ask.schema)
            .await;
        note_credit_outcome(link.provider, &link.client.credit_scope(), &result);
        Some(match result {
            Ok((value, _usage)) => {
                link.record(true);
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
        })
    }
}
