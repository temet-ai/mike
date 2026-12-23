use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::splice::InjectedBlocks;

const TRIED_AGAIN_AFTER: [&str; 2] = ["refusal", "max_tokens"];

#[derive(Debug, Clone, Default)]
pub struct AwaitedAnswer(Arc<AtomicBool>);

impl AwaitedAnswer {
    pub fn arrived(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn given_by(&self, reply: &Value) {
        let stopped = reply.get("stop_reason").and_then(Value::as_str);
        if stopped.is_some_and(|reason| !TRIED_AGAIN_AFTER.contains(&reason)) {
            self.arrived();
        }
    }

    pub fn is_outstanding(&self) -> bool {
        !self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone)]
pub struct Attempt {
    pub words: u64,
    pub exact: Option<u64>,
    pub after_reply: Option<u64>,
    pub block: InjectedBlocks,
    pub answer: AwaitedAnswer,
}

impl Attempt {
    pub fn is_recorded_under(&self, identities: &[u64]) -> bool {
        identities.contains(&self.exact.unwrap_or(self.words))
    }
}
