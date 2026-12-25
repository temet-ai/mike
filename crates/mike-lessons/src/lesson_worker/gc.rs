use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub async fn run_gc(persist: &PersistHandle) -> Result<bool, PersistError> {
    let lessons = persist.lessons();
    let mut tx = persist.pool().begin().await?;
    if !lessons.try_lock_upkeep(&mut tx).await? {
        return Ok(false);
    }
    let abandoned = lessons.fail_abandoned_runs(&mut tx).await?;
    let run = lessons
        .start_consolidation_run(&mut tx, "gc", "schedule")
        .await?;
    let (archived, deleted) = lessons.gc_expired_lessons(&mut tx, run).await?;
    lessons
        .finish_consolidation_run(&mut tx, run, "completed", None)
        .await?;
    lessons.delete_earlier_empty_gc_runs(&mut tx, run).await?;
    tx.commit().await?;
    log_changes(abandoned, archived, deleted);
    Ok(true)
}

fn log_changes(abandoned: u64, archived: u64, deleted: u64) {
    if abandoned + archived + deleted > 0 {
        tracing::info!(
            abandoned,
            archived,
            deleted,
            "lesson_worker: expired lessons removed and abandoned runs closed"
        );
    }
}
