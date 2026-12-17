use chrono::{DateTime, Utc};

use super::{Link, SideCallChain};
use crate::llm::saved_breaker::Pause;
use crate::machine_state::LeftOut;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedModel {
    pub position: usize,
    pub model: String,
    pub reason: String,
    pub since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRoute {
    pub runs_on: Option<String>,
    pub runs_locally: bool,
    pub skipped: Vec<SkippedModel>,
    pub fallback_limit: u32,
}

impl SkippedModel {
    pub(super) fn incapable(position: usize, model: &str, missing: LeftOut) -> Self {
        Self {
            position,
            model: model.to_owned(),
            reason: missing.reason,
            since: missing.since,
        }
    }

    pub(super) fn unbuilt(position: usize, model: &str) -> Self {
        Self {
            position,
            model: model.to_owned(),
            reason: "mike has no working client for it; check its provider's key".to_owned(),
            since: None,
        }
    }

    fn paused(link: &Link, pause: Pause) -> Self {
        let until = pause.until.map_or_else(String::new, |until| {
            format!(" until {}", until.format("%Y-%m-%d %H:%M UTC"))
        });
        let error = pause
            .last_error
            .map_or_else(String::new, |error| format!("; last error: {error}"));
        Self {
            position: link.position,
            model: link.client.model().to_owned(),
            reason: format!("paused{until} after failing{error}"),
            since: pause.since,
        }
    }
}

impl SideCallChain {
    pub fn call_route(&self) -> CallRoute {
        let mut skipped = self.left_out.clone();
        let mut runnable = Vec::new();
        for link in &self.links {
            match link.pause() {
                Some(pause) => skipped.push(SkippedModel::paused(link, pause)),
                None => runnable.push(link),
            }
        }
        let first = runnable.first();
        if let Some(first) = first {
            skipped.retain(|model| model.position < first.position);
        }
        skipped.sort_by_key(|model| model.position);
        CallRoute {
            runs_on: first.map(|link| link.client.model().to_owned()),
            runs_locally: first.is_some_and(|link| link.is_local()),
            skipped,
            fallback_limit: runnable
                .iter()
                .filter(|link| !link.is_local())
                .map(|link| self.fallback_limit_for(link.provider))
                .max()
                .unwrap_or(0),
        }
    }
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
