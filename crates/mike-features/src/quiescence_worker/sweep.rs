use std::sync::Arc;

use crate::analysis::embeddings::EmbeddingService;
use crate::config::steerer::SteererConfig;
use crate::store::persistence::PersistHandle;

pub struct SweepContext<'a> {
    pub persist: &'a PersistHandle,
    pub key_slot: &'a crate::llm::key::OpenRouterKeySlot,
    pub config: &'a SteererConfig,
    pub settings: &'a crate::mike_state::InForce,
    pub usage_sink: Option<&'a Arc<dyn crate::llm::LlmUsageSink>>,
    pub embedding: &'a EmbeddingService,
    pub lessons: &'a dyn crate::state::lesson_hooks::LessonHooks,
    pub toggles: &'a crate::mike_state::InForce,
}

impl SweepContext<'_> {
    pub fn decision_env(&self) -> crate::llm::decisions::env::DecisionEnv {
        crate::llm::decisions::env::DecisionEnv::new(
            self.persist.clone(),
            self.toggles.toggles().decisions,
            self.settings.settings(),
        )
    }
}
