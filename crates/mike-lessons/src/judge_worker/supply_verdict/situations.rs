use super::Tick;
use crate::analysis::EmbeddingService;
use crate::lesson_worker::relevance::record_embedder_key;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) async fn refresh(service: &EmbeddingService, persist: &PersistHandle, tick: &mut Tick) {
    let Tick::Ran(pass) = tick else {
        return;
    };
    let Some(embedder) = record_embedder_key(persist, service).await else {
        return;
    };
    if let Err(error) = rebuild(persist, &service.model_name(), &embedder).await {
        tracing::warn!(%error, "supply_verdict: lesson situations not rebuilt");
        pass.storage_failed(error.to_string());
    }
}

async fn rebuild(persist: &PersistHandle, model: &str, embedder: &str) -> Result<(), PersistError> {
    let rows = persist
        .lessons()
        .refresh_lesson_situations(model, embedder)
        .await?;
    tracing::debug!(rows, "supply_verdict: lesson situations rebuilt");
    Ok(())
}

#[cfg(test)]
#[path = "situations_tests.rs"]
mod tests;
