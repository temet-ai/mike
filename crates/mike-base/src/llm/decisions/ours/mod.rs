pub mod claude;
pub mod local;
pub mod plan_share;
pub mod prompt;
pub mod routes;

#[cfg(test)]
mod local_tests;

use std::time::Duration;

use serde_json::Value;

use super::breaker::Breaker;
use super::record::CallResult;
use super::{DecisionRequest, DecisionResponse};
use crate::llm::{LlmError, OpenRouterClient};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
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
        _ => "transport_error",
    }
}

#[derive(Clone)]
enum By {
    Local(LocalModel),
    Claude {
        client: Box<OpenRouterClient>,
        most_pct: i64,
    },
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
        let by = match engine {
            Engine::Local => By::Local(LocalModel::of(overlay)),
            Engine::Claude => By::Claude {
                client: Box::new(claude::client(base).ok()?),
                most_pct: overlay.decisions_claude_plan_share_pct,
            },
        };
        let lane = routes::lane(point);
        Some(Self {
            by,
            point,
            lane,
            within: lane.within(engine),
        })
    }

    #[must_use]
    pub fn inline(mut self, limit: Duration) -> Self {
        self.lane = Lane::Waited;
        self.within = match self.by {
            By::Local(_) => limit,
            By::Claude { .. } => INLINE_CLAUDE,
        };
        self
    }

    pub fn model(&self) -> &str {
        match &self.by {
            By::Local(model) => model.name(),
            By::Claude { client, .. } => client.model(),
        }
    }

    pub fn is_waited_for(&self) -> bool {
        self.lane == Lane::Waited
    }

    pub fn breaker(&self) -> Option<&'static Breaker> {
        match self.by {
            By::Local(_) => Some(&super::breaker::LOCAL),
            By::Claude { .. } => None,
        }
    }

    pub async fn answer(
        &self,
        request: &DecisionRequest,
        caller: &OpenRouterClient,
        persist: &PersistHandle,
    ) -> Answered {
        match &self.by {
            By::Local(model) => {
                model
                    .answer(self.point, request, self.lane, self.within)
                    .await
            }
            By::Claude { client, most_pct } => {
                let client = client.with_call_context(caller.call_context());
                let room = plan_share::left_for_decisions(persist, *most_pct).await;
                claude::answer(&client, request, self.within, room).await
            }
        }
    }
}
