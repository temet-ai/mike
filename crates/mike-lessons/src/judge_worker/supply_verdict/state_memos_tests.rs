use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::LEASE_ROLE;
use super::deferred::{DEFERRED, Reloaded, STANDING_COVERED, cover_standing, defer, is_deferred};
use crate::state_store::worker::WorkerKey;
use crate::state_store::writer::flush_once;
use crate::state_store::{
    KeySource, Read, StateStore, WORKER_READ_BUDGET, WorkerMemo, queue, session_memos,
};
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::supplied_items::PendingVerdict;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::{PersistError, PersistHandle};

fn item(item_id: i64, session_uuid: Uuid) -> PendingVerdict {
    PendingVerdict {
        item_id,
        item_kind: "lesson".to_owned(),
        route: "proxy".to_owned(),
        item_text: "Run the narrow test first".to_owned(),
        session_id: 1,
        session_uuid,
        turn_id: 1,
        user_prompt: None,
        final_assistant_text: None,
        tools_used: Vec::new(),
        files_touched: Vec::new(),
        reaction: None,
        next_message: None,
        supplied_tool_calls: Vec::new(),
        span: Vec::new(),
    }
}

async fn flush(persist: &PersistHandle) {
    let sink = PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    };
    flush_once(queue(), &sink, false).await;
}

#[tokio::test]
async fn verdict_deferred_survives_reopen() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    queue().set_accepting(true);
    let now = Utc::now();
    let refused = item(9_000_001, f.session);
    let other = item(9_000_002, f.session);
    defer(&refused, now);
    flush(&f.handle).await;
    assert!(queue().is_empty());

    session_memos().forget_all();
    session_memos().install_source(Arc::new(f.handle.clone()));
    let session = f.session.to_string();
    assert_eq!(DEFERRED.get(&session, "9000001"), Read::Unknown);
    let mut reloaded = Reloaded::default();
    assert!(is_deferred(&refused, &mut reloaded, now + Duration::minutes(10)).await);
    assert!(!is_deferred(&other, &mut reloaded, now + Duration::minutes(10)).await);
    assert_eq!(
        DEFERRED.get(&session, "9000001"),
        Read::Known(Some(Arc::new(now + Duration::hours(super::DEFER_HOURS))))
    );
    assert!(!is_deferred(&refused, &mut Reloaded::default(), now + Duration::hours(3)).await);
    Ok(())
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
