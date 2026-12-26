use super::super::scripted::database;
use super::{Backlog, Bindings, UNBOUND_WATCHED, WORKER, Wait, recorded_pass};
use crate::change_feed::ChangeFeed;
use crate::worker_state::WorkerRecord;

#[tokio::test]
async fn a_pass_that_cannot_read_its_bindings_is_recorded_as_failed() -> anyhow::Result<()> {
    let Some((db, persist)) = database().await? else {
        return Ok(());
    };
    let feed = ChangeFeed::default();
    let record = WorkerRecord::detached(WORKER);
    let (mut bindings, mut backlog) = (Bindings::default(), Backlog::default());
    let since = feed.generation();

    let wait = recorded_pass(&persist, &feed, &mut bindings, &mut backlog, &record, since).await;
    assert_eq!(wait, Wait::Change(&UNBOUND_WATCHED));
    assert_eq!(record.row().last_outcome.as_deref(), Some("ran_empty"));

    sqlx::query("ALTER TABLE runtime.threads RENAME COLUMN namespace_id TO moved")
        .execute(persist.pool())
        .await?;
    let wait = recorded_pass(&persist, &feed, &mut bindings, &mut backlog, &record, since).await;
    let row = record.row();
    assert_eq!(wait, Wait::Interval);
    assert_eq!(row.last_outcome.as_deref(), Some("failed"));
    let error = row.last_error.unwrap_or_default();
    assert!(error.contains("namespace_id"), "{error}");
    db.cleanup().await
}
