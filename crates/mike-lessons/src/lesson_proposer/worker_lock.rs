use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

type WorkerLock = sqlx::Transaction<'static, sqlx::Postgres>;

pub(super) async fn take(persist: &PersistHandle) -> Result<Option<WorkerLock>, PersistError> {
    persist
        .lessons()
        .lock_lesson_proposer()
        .await
        .inspect_err(|error| tracing::warn!(%error, "lesson_proposer: failed to lock worker"))
}

pub(super) async fn give_up(lock: WorkerLock) {
    if let Err(error) = lock.rollback().await {
        tracing::warn!(%error, "lesson_proposer: failed to unlock worker");
    }
}
