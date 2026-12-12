use std::sync::Arc;

use super::OpenRouterClient;
use crate::llm::LlmError;
use crate::llm::model_ref::Provider;
use crate::llm::usage::LlmCallRecord;
use crate::store::persistence::llm_admission::AdmissionRequest;
use crate::store::persistence::{ActiveDbTarget, PersistHandle};

impl OpenRouterClient {
    pub(super) fn admit_paid(&self, provider: Provider) -> Result<(), LlmError> {
        if provider == Provider::OpenRouter {
            self.admit_session()?;
        } else {
            self.refuse_over_cap()?;
        }
        self.admit_credit(provider)?;
        let limiter = &self.inner.limiter;
        let reservation = self.inner.reservation.as_ref();
        if provider.needs_openrouter_key() {
            self.require_api_key()?;
            if self.admission_store().is_some() {
                return limiter.admit_spend(self.inner.role);
            }
            return limiter.admit(self.inner.role, reservation);
        }
        if self.admission_store().is_some() {
            return Ok(());
        }
        limiter.admit_unbilled(self.inner.role, reservation)
    }

    pub(crate) fn admission_store(&self) -> Option<PersistHandle> {
        self.inner
            .usage_sink
            .as_ref()
            .and_then(|sink| sink.admission_store())
            .or_else(|| self.inner.decision_store.clone())
    }

    pub(crate) fn with_fallback_limit(&self, limit: u32) -> Self {
        let mut inner = (*self.inner).clone();
        inner.fallback_limit = Some(limit);
        Self {
            inner: Arc::new(inner),
        }
    }

    pub(super) async fn shared_admitted(&self, provider: Provider) -> Result<Self, LlmError> {
        let Some(store) = self.admission_store() else {
            return Ok(self.clone());
        };
        if store.active_target() == ActiveDbTarget::LocalFallback {
            return Err(LlmError::ProviderUnavailable {
                model: self.inner.model.clone(), provider: provider.display_name(),
                missing: "shared call admission is unavailable while the capture database is in local fallback".to_owned(),
            });
        }
        let cap = store
            .in_force()
            .map_or_else(crate::session_state::actors::cap, |state| {
                state.settings().session_actors_daily_call_cap
            });
        let request = AdmissionRequest {
            attempt_uuid: uuid::Uuid::new_v4(),
            scope: if provider == Provider::Local {
                "local"
            } else {
                self.inner.limiter.scope()
            },
            role: self.inner.role,
            provider,
            context: self.inner.call_context,
            limits: self.inner.limiter.limits(),
            session_cap: cap.max(1),
            fallback_limit: self.inner.fallback_limit,
        };
        let id = store.admit_llm_call(&request).await?;
        if provider != Provider::Local {
            self.inner
                .limiter
                .note_admitted(self.inner.role, self.inner.reservation.as_ref());
        }
        if let Some(session_id) = request.context.session_id
            && request.context.actor.is_none_or(|actor| {
                !crate::session_state::actors::UNCOUNTED_ACTORS.contains(&actor)
            })
        {
            crate::session_state::actors::calls::forget(session_id);
        }
        let mut inner = (*self.inner).clone();
        inner.admission_id = Some(id);
        Ok(Self {
            inner: Arc::new(inner),
        })
    }

    pub(super) fn publish_call(&self, call: LlmCallRecord, enabled: bool) {
        if enabled && let Some(sink) = &self.inner.usage_sink {
            match self.inner.admission_id {
                Some(id) => sink.record_admitted(id, call),
                None => sink.record(call),
            }
        } else if let (Some(id), Some(store)) = (self.inner.admission_id, self.admission_store()) {
            let outcome = call.outcome.as_str();
            tokio::spawn(async move {
                if let Err(error) = store.settle_unrecorded_llm_admission(id, outcome).await {
                    tracing::warn!(admission_id = id, %error, "call receipt remains uncertain");
                }
            });
        }
    }
}
