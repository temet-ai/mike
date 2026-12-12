use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::LEASE_ROLE;
use super::deferred::{STANDING_COVERED, cover_standing};
use crate::state_store::worker::WorkerKey;
use crate::state_store::writer::flush_once;
use crate::state_store::{KeySource, Read, StateStore, WORKER_READ_BUDGET, WorkerMemo, queue};
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::{PersistError, PersistHandle};

async fn flush(persist: &PersistHandle) {
    let sink = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    flush_once(queue(), &sink, false).await;
}

struct Saved(PersistHandle);

impl KeySource<WorkerKey, WorkerMemo> for Saved {
    fn load<'a>(
        &'a self,
        key: &'a WorkerKey,
    ) -> BoxFuture<'a, Result<Option<WorkerMemo>, PersistError>> {
        Box::pin(async move {
            Ok(self
                .0
                .load_worker_memo(&key.0, &key.1)
                .await?
                .map(WorkerMemo))
        })
    }
}

#[tokio::test]
async fn standing_covered_survives_reopen() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    queue().set_accepting(true);
    let before = Utc::now() - Duration::minutes(30);
    cover_standing(before);
    flush(&f.handle).await;
    assert!(queue().is_empty());

    let reopened: StateStore<WorkerKey, WorkerMemo> = StateStore::new("worker_memos", 16);
    reopened.install_source(Arc::new(Saved(f.handle.clone())));
    let key = (LEASE_ROLE.name.to_owned(), STANDING_COVERED.to_owned());
    assert_eq!(reopened.get(&key), Read::Unknown);
    let Read::Known(Some(WorkerMemo(value))) = reopened.get_or_load(&key, WORKER_READ_BUDGET).await
    else {
        anyhow::bail!("the covered bound did not come back");
    };
    let covered: DateTime<Utc> = serde_json::from_value(value)?;
    assert_eq!(covered, before);
    Ok(())
}
