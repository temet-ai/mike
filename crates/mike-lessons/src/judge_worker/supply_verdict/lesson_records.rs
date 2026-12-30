use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Utc};

use super::Tick;
use crate::lesson_use::examples::{examples, records_at};
use crate::lesson_use::sync::sync_lesson_examples;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(super) async fn refresh(persist: &PersistHandle, tick: &mut Tick, now: DateTime<Utc>) {
    let Tick::Ran(pass) = tick else {
        return;
    };
    if let Err(error) = follow_the_receipts(persist, now).await {
        tracing::warn!(%error, "lesson records: the newest receipts were not counted");
        pass.storage_failed(error.to_string());
    }
}

static COUNTED: Mutex<Option<String>> = Mutex::new(None);

fn is_counted(evidence: &str) -> bool {
    let last = COUNTED.lock().unwrap_or_else(PoisonError::into_inner);
    last.as_deref() == Some(evidence)
}

async fn follow_the_receipts(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<(), PersistError> {
    let Some(embedder) = persist.knowledge().current_semantic_embedder().await? else {
        return Ok(());
    };
    let mark = persist.lessons().selection_evidence_mark().await?;
    let evidence = format!("{}|{mark}", embedder.embedder_key);
    if is_counted(&evidence) {
        return Ok(());
    }
    rebuild(persist, (&embedder.embedder_key, &embedder.model), now).await?;
    *COUNTED.lock().unwrap_or_else(PoisonError::into_inner) = Some(evidence);
    Ok(())
}

async fn rebuild(
    persist: &PersistHandle,
    embedder: (&str, &str),
    now: DateTime<Utc>,
) -> Result<(), PersistError> {
    let lessons = persist.lessons();
    let known_at = lessons.newest_lesson_receipt_at().await?.unwrap_or(now);
    let found = lessons.selection_evidence(known_at, embedder).await?;
    let basis = found.basis.clone();
    let (records, examples) = tokio::task::spawn_blocking(move || {
        (records_at(&found, known_at), examples(&found, known_at))
    })
    .await
    .map_err(|error| PersistError::DataInvariant(format!("lesson records: {error}")))?;
    let rows = lessons
        .replace_lesson_receipt_records(&records, known_at, embedder.1, &basis)
        .await?;
    let synced = sync_lesson_examples(persist, &examples).await?;
    tracing::debug!(rows, ?synced, "lesson records: rebuilt");
    Ok(())
}

#[cfg(test)]
#[path = "lesson_records_tests.rs"]
mod tests;
