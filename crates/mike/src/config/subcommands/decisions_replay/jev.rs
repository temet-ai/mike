use std::collections::BTreeMap;
use std::future::Future;

use anyhow::Result;

use crate::llm::decisions::ours::Ours;
use crate::llm::decisions::{Answer, DecisionRequest};
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;

pub(super) const NOT_HERE: &str = "not_on_this_machine";
pub(super) const LEFT_OUT: &str = "left_out_or_gone";
const RECORD: &str = "SELECT decisions.replay_may_read_record($1)";
const SESSION: &str = "SELECT decisions.replay_may_read_session($1)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Record(i64),
    Session(i64),
}

pub(super) enum Reply {
    Answered {
        model: String,
        answers: BTreeMap<String, Answer>,
        cost_usd: Option<f64>,
        latency_ms: Option<i32>,
    },
    Failed(String),
}

pub(super) trait Jev {
    fn model(&self) -> &str;
    fn ask(&self, source: Source, request: &DecisionRequest) -> impl Future<Output = Reply>;
}

pub(super) struct LiveJev {
    ours: Ours,
    persist: PersistHandle,
}

pub(super) async fn on_this_machine(
    point: &'static str,
    overlay: &SettingsOverlay,
) -> Result<Ours> {
    let ours = Ours::at(point, overlay);
    anyhow::ensure!(
        ours.is_on_this_machine().await,
        "a replay sends what sessions said to mike's decision model, and local_answers.url is not on this machine. Run it on the machine that serves the model. No session text was read or sent."
    );
    Ok(ours)
}

impl LiveJev {
    pub(super) async fn connect(persist: &PersistHandle, point: &'static str) -> Result<Self> {
        let overlay = super::super::decisions::overlay(persist).await?;
        Ok(Self {
            ours: on_this_machine(point, &overlay).await?,
            persist: persist.clone(),
        })
    }

    async fn may_send(&self, source: Source) -> bool {
        let (rule, id) = match source {
            Source::Record(id) => (RECORD, id),
            Source::Session(id) => (SESSION, id),
        };
        sqlx::query_scalar(rule)
            .bind(id)
            .fetch_one(self.persist.pool())
            .await
            .unwrap_or(false)
    }
}

impl Jev for LiveJev {
    fn model(&self) -> &str {
        self.ours.model()
    }

    async fn ask(&self, source: Source, request: &DecisionRequest) -> Reply {
        if !self.ours.is_on_this_machine().await {
            return Reply::Failed(NOT_HERE.to_owned());
        }
        if !self.may_send(source).await {
            return Reply::Failed(LEFT_OUT.to_owned());
        }
        let (_, call, result) = self.ours.answer(request).await;
        match result {
            Ok(response) => Reply::Answered {
                model: response.model,
                answers: response.answers,
                cost_usd: response.usage.cost_usd,
                latency_ms: response.usage.latency_ms,
            },
            Err(_) => Reply::Failed(call.outcome.to_owned()),
        }
    }
}

#[cfg(test)]
#[path = "jev_tests.rs"]
mod tests;
