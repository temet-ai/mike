pub mod claude;
pub mod local;
pub mod prompt;
pub mod routes;

#[cfg(test)]
mod local_tests;
#[cfg(test)]
mod plan_share_tests;

use std::time::Duration;

use serde_json::Value;

use super::breaker::Breaker;
use super::record::CallResult;
use super::{DecisionRequest, DecisionResponse};
use crate::llm::{LlmError, OpenRouterClient};
use crate::settings::SettingsOverlay;
use local::LocalModel;
use routes::{Engine, Lane};

const INLINE_CLAUDE: Duration = Duration::from_secs(6);

pub type Answered = (Value, CallResult, Result<DecisionResponse, LlmError>);

fn outcome_of(error: &LlmError) -> &'static str {
    match error {
        LlmError::Timeout => "timeout",
        LlmError::Http { .. } => "http_error",
        LlmError::Schema(_) => "schema_error",
        LlmError::RateLimited { .. } => "refused_rate",
        LlmError::CeilingExceeded { .. } | LlmError::UsageLimited { .. } => "refused_ceiling",
        LlmError::SpendCeilingExceeded { .. } => "refused_spend",
        LlmError::SessionCapReached { .. } => "refused_session_cap",
        LlmError::PlanLeftToSessions { .. } | LlmError::ProviderUnavailable { .. } => {
            "refused_admission"
        }
        _ => "transport_error",
    }
}

#[derive(Clone)]
enum By {
    Local(LocalModel),
    Claude(Box<OpenRouterClient>),
}

#[derive(Clone)]
pub struct Ours {
    by: By,
    point: &'static str,
    lane: Lane,
    within: Duration,
}

impl Ours {
    pub fn at(
        point: &'static str,
        base: &OpenRouterClient,
        overlay: &SettingsOverlay,
    ) -> Option<Self> {
        let engine = routes::engine(point, &overlay.decisions_local_points)?;
        let lane = routes::lane(point);
        let within = lane.within(engine);
        let by = match engine {
            Engine::Local => By::Local(LocalModel::of(overlay)),
            Engine::Claude => {
                let client = claude::client(base, overlay, within).ok()?;
                By::Claude(Box::new(if lane == Lane::Background {
                    client
                } else {
                    client.with_somebody_waiting()
                }))
            }
        };
        Some(Self {
            by,
            point,
            lane,
            within,
        })
    }

    #[must_use]
    pub fn inline(mut self, limit: Duration) -> Self {
        self.lane = Lane::Waited;
        self.within = limit;
        if let By::Claude(client) = &mut self.by {
            self.within = INLINE_CLAUDE;
            **client = client
                .with_one_cli_try(INLINE_CLAUDE)
                .with_somebody_waiting();
        }
        self
    }

    pub fn model(&self) -> &str {
        match &self.by {
            By::Local(model) => model.name(),
            By::Claude(client) => client.model(),
        }
    }

    pub fn is_waited_for(&self) -> bool {
        self.lane == Lane::Waited
    }

    pub fn breaker(&self) -> Option<&'static Breaker> {
        match self.by {
            By::Local(_) => Some(&super::breaker::LOCAL),
            By::Claude(_) => Some(&super::breaker::CLAUDE),
        }
    }

    pub async fn answer(&self, request: &DecisionRequest, caller: &OpenRouterClient) -> Answered {
        match &self.by {
            By::Local(model) => {
                model
                    .answer(self.point, request, self.lane, self.within)
                    .await
            }
            By::Claude(client) => {
                let client = client.with_call_context(caller.call_context());
                claude::answer(&client, request, self.within).await
            }
        }
    }
}
