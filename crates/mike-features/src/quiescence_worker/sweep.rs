use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use tokio::sync::RwLock;

use crate::analysis::embeddings::EmbeddingService;
use crate::config::steerer::SteererConfig;
use crate::llm::OpenRouterClient;
use crate::steerer::registry::SteererRegistry;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;

pub struct SweepContext<'a> {
    pub persist: &'a PersistHandle,
    pub store: &'a Arc<RwLock<RequestStore>>,
    pub steerer_registry: &'a Arc<ArcSwap<SteererRegistry>>,
    pub key_slot: &'a crate::llm::key::OpenRouterKeySlot,
    pub config: &'a SteererConfig,
    pub settings: &'a crate::mike_state::InForce,
    pub usage_sink: Option<&'a Arc<dyn crate::llm::LlmUsageSink>>,
    pub remote_control_streams: &'a crate::proxy::remote_control::ReplyStreams,
    pub injection_gate: &'a std::sync::Arc<crate::injection::InjectionGate>,
    pub embedding: &'a EmbeddingService,
    pub lessons: &'a dyn crate::state::lesson_hooks::LessonHooks,
    pub toggles: &'a crate::mike_state::InForce,
    pub records: &'a super::Records,
}

impl SweepContext<'_> {
    pub fn decision_env(
        &self,
        client: &OpenRouterClient,
    ) -> crate::llm::decisions::env::DecisionEnv {
        crate::llm::decisions::env::DecisionEnv::new(
            client.clone(),
            self.persist.clone(),
            self.toggles.toggles().decisions,
            self.settings.settings(),
        )
    }

    pub fn push_deps(&self) -> crate::proxy::remote_control::inject::PushDeps {
        crate::proxy::remote_control::inject::PushDeps {
            persist: Some(self.persist.clone()),
            remote_control_streams: self.remote_control_streams.clone(),
            gate: self.injection_gate.clone(),
            store: self.store.clone(),
        }
    }
}

pub(super) fn build_base_llm_client(ctx: &SweepContext<'_>) -> Option<OpenRouterClient> {
    let config = ctx.config;
    let model = ctx.settings.settings().live_steerer_model(&config.model);
    match OpenRouterClient::new(
        String::new(),
        model,
        Some(config.openrouter_base_url.clone()),
        Some(Duration::from_secs(config.request_timeout_secs)),
    ) {
        Ok(llm) => Some(
            llm.with_attribution(crate::llm::LlmRole::Steerer, ctx.usage_sink)
                .with_live_settings(crate::settings::steerer_live_source(ctx.settings)),
        ),
        Err(_) => {
            log_llm_client_build_failed();
            None
        }
    }
}

fn log_llm_client_build_failed() {
    tracing::warn!("quiescence_worker: failed to build base OpenRouter client — skipping sweep");
}
