use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub async fn run_gc(persist: &PersistHandle) -> Result<bool, PersistError> {
    let lessons = persist.lessons();
    let mut tx = persist.pool().begin().await?;
    if !lessons.try_lock_upkeep(&mut tx).await? {
        return Ok(false);
    }
    let run = lessons
        .start_consolidation_run(&mut tx, "gc", "schedule")
        .await?;
    let (archived, deleted) = lessons.gc_expired_lessons(&mut tx, run).await?;
    if archived + deleted == 0 {
        tx.rollback().await?;
        return Ok(true);
    }
    lessons
        .finish_consolidation_run(&mut tx, run, "completed", None)
        .await?;
    tx.commit().await?;
    tracing::info!(
        archived,
        deleted,
        "lesson_worker: expired lessons archived or deleted"
    );
    Ok(true)
}
