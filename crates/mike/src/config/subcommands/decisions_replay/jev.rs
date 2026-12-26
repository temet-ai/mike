use std::collections::BTreeMap;
use std::future::Future;

use anyhow::Result;

use crate::llm::decisions::ours::Ours;
use crate::llm::decisions::{Answer, DecisionRequest};
use crate::store::persistence::PersistHandle;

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
    fn ask(&self, request: &DecisionRequest) -> impl Future<Output = Reply>;
}

pub(super) struct LiveJev {
    ours: Ours,
}

impl LiveJev {
    pub(super) async fn connect(persist: &PersistHandle, point: &'static str) -> Result<Self> {
        let overlay = super::super::decisions::overlay(persist).await?;
        Ok(Self {
            ours: Ours::at(point, &overlay),
        })
    }
}

impl Jev for LiveJev {
    fn model(&self) -> &str {
        self.ours.model()
    }

    async fn ask(&self, request: &DecisionRequest) -> Reply {
        let (_, _, result) = self.ours.answer(request).await;
        match result {
            Ok(response) => Reply::Answered {
                model: response.model,
                answers: response.answers,
                cost_usd: response.usage.cost_usd,
                latency_ms: response.usage.latency_ms,
            },
            Err(error) => Reply::Failed(error.to_string()),
        }
    }
}
