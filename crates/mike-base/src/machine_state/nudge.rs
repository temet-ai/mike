use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, PoisonError};

use tokio::sync::Notify;

use super::Capability;
use crate::llm::LlmError;
use crate::llm::model_ref::Provider;

#[derive(Default)]
pub struct Nudges {
    waiting: Mutex<HashSet<Capability>>,
    arrived: Notify,
}

impl Nudges {
    pub fn global() -> &'static Nudges {
        static NUDGES: OnceLock<Nudges> = OnceLock::new();
        NUDGES.get_or_init(Nudges::default)
    }

    pub fn push(&self, capability: Capability) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(capability);
        self.arrived.notify_one();
    }

    pub fn take(&self) -> Vec<Capability> {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .collect()
    }

    pub async fn arrived(&self) {
        self.arrived.notified().await;
    }
}

pub fn nudge(capability: Capability) {
    Nudges::global().push(capability);
}

pub fn nudge_after_failure(provider: Provider, error: &LlmError) {
    if let Some(capability) = capability_for_failure(provider, error) {
        nudge(capability);
    }
}

pub fn capability_for_failure(provider: Provider, error: &LlmError) -> Option<Capability> {
    if error.is_refusal() {
        return None;
    }
    let credential = error.is_credential_failure();
    let unreachable = matches!(error, LlmError::Timeout | LlmError::Transport(_));
    let cli_fault = !matches!(
        error,
        LlmError::Schema(_) | LlmError::OutputTruncated { .. }
    );
    match provider {
        Provider::OpenRouter => credential.then_some(Capability::OpenRouterKey),
        Provider::Local if credential => Some(Capability::LocalLlmKey),
        Provider::Local => unreachable.then_some(Capability::LocalLlmEndpoint),
        Provider::Claude => cli_fault.then_some(Capability::ClaudeCli),
        Provider::Codex => cli_fault.then_some(Capability::CodexCli),
        Provider::Agy => cli_fault.then_some(Capability::AgyCli),
    }
}
