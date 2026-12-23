use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::splice::InjectedBlocks;

#[derive(Debug, Clone, Default)]
pub struct AwaitedAnswer(Arc<AtomicBool>);

impl AwaitedAnswer {
    pub fn arrived(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn streamed(&self, reply: &Value) {
        if reply.get("stop_reason").is_some_and(Value::is_string) {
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
