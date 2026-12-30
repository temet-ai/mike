pub mod fit;
mod here;
pub mod local;
mod one_by_one;
mod parts;
pub mod prompt;
pub mod routes;
mod sheet;
pub mod together;

#[cfg(test)]
mod lane_tests;
#[cfg(test)]
mod local_tests;
#[cfg(test)]
mod pieces_tests;
#[cfg(test)]
mod plan_share_tests;

use std::time::Duration;

use serde_json::Value;

use super::record::CallResult;
use super::{DecisionRequest, DecisionResponse};
use crate::llm::LlmError;
use crate::settings::SettingsOverlay;
use local::LocalModel;
use routes::Lane;

pub type Answered = (Value, CallResult, Result<DecisionResponse, LlmError>);

fn outcome_of(error: &LlmError) -> &'static str {
    match error {
        LlmError::Timeout => "timeout",
        LlmError::Http { .. } => "http_error",
        LlmError::Schema(_) => "schema_error",
        LlmError::ProviderUnavailable { .. } => "refused_admission",
        _ => "transport_error",
    }
}

#[derive(Clone)]
pub struct Ours {
    model: LocalModel,
    point: &'static str,
    lane: Lane,
    within: Duration,
}

impl Ours {
    pub fn at(point: &'static str, overlay: &SettingsOverlay) -> Self {
        let lane = routes::lane(point);
        Self {
            model: LocalModel::of(overlay),
            point,
            lane,
            within: lane.within(),
        }
    }

    pub async fn is_on_this_machine(&self) -> bool {
        here::is_on_this_machine(self.model.url()).await
    }

    pub fn beside(&self, point: &'static str) -> Self {
        let lane = routes::lane(point);
        Self {
            model: self.model.clone(),
            point,
            lane,
            within: lane.within(),
        }
    }

    #[must_use]
    pub fn inline(mut self, limit: Duration) -> Self {
        self.lane = Lane::Waited;
        self.within = limit;
        self
    }

    #[must_use]
    pub fn soon(mut self) -> Self {
        self.lane = Lane::Soon;
        self.within = Lane::Soon.within();
        self
    }

    pub fn model(&self) -> &str {
        self.model.name()
    }

    pub fn within(&self, state: &Value) -> Duration {
        self.turn_of(state).1
    }

    fn turn_of(&self, state: &Value) -> (Lane, Duration) {
        if self.lane == Lane::Soon && fit::is_long_and_read_whole(self.point, state) {
            (Lane::Background, Lane::Background.within())
        } else {
            (self.lane, self.within)
        }
    }

    pub fn revision(&self) -> String {
        self.model.revision(self.point)
    }

    pub fn is_waited_for(&self) -> bool {
        self.lane == Lane::Waited
    }

    pub async fn has_loaded(&self, within: Duration) -> bool {
        self.model.has_loaded(within).await
    }

    pub async fn answer(&self, request: &DecisionRequest) -> Answered {
        let (lane, within) = self.turn_of(&request.state);
        self.model.answer(self.point, request, lane, within).await
    }
}
