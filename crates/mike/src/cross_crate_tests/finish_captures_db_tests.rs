use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{RwLock, mpsc};
use tokio_util::task::TaskTracker;

use crate::in_flight::InFlightRegistry;
use crate::serve::drain::{DrainOutcome, finish_captures};
use crate::store::RequestStore;
use crate::store::models::{ProxyEvent, RequestId, RequestStatus};
use crate::store::persistence::test_support::TestDb;
use crate::store::persistence::{PersistHandle, RowState};
use crate::store::retention::RetentionPolicy;
use crate::store::tests::make_test_request;
use crate::store::updater::{StoreUpdaterSpawnArgs, spawn_store_updater};

const LIMIT: Duration = Duration::from_secs(10);

struct Stream {
    id: RequestId,
    events: mpsc::Sender<ProxyEvent>,
}

impl Stream {
    async fn start(
        store: &Arc<RwLock<RequestStore>>,
        handle: &PersistHandle,
        tracker: &TaskTracker,
    ) -> Self {
        let mut req = make_test_request(None, &uuid::Uuid::new_v4().to_string());
        req.is_streaming = true;
        req.status = RequestStatus::Pending;
        RequestStore::capture_request_stub(store, &mut req, true).await;
        let id = req.id;
        store.write().await.insert(req);
        let (events, event_rx) = mpsc::channel(8);
        spawn_store_updater(
            StoreUpdaterSpawnArgs {
                store: store.clone(),
                event_rx,
                request_id: id,
                in_flight: Arc::new(InFlightRegistry::with_capacity(8)),
                persist: Some(handle.clone()),
                response_hook: None,
            },
            tracker,
        );
        Self { id, events }
    }

    async fn says(&self, text: &str) -> anyhow::Result<()> {
        let id = self.id;
        let text = text.to_owned();
        Ok(self.events.send(ProxyEvent::TextDelta { id, text }).await?)
    }

    async fn ends(&self) -> anyhow::Result<()> {
        Ok(self
            .events
            .send(ProxyEvent::ResponseComplete {
                id: self.id,
                stop_reason: Some("end_turn".to_owned()),
                stop_details: None,
                usage: None,
            })
            .await?)
    }
}

async fn recorded(
    handle: &PersistHandle,
    id: RequestId,
) -> anyhow::Result<(String, Option<String>)> {
    Ok(sqlx::query_as(
        "SELECT st.code, (SELECT string_agg(b.content, '' ORDER BY b.seq_ord)
                            FROM responses.stream_blocks b WHERE b.request_id = r.id)
           FROM requests.requests r JOIN requests.statuses st ON st.id = r.status_id
          WHERE r.id = $1",
    )
    .bind(i64::try_from(id.as_u64())?)
    .fetch_one(handle.pool())
    .await?)
}

async fn drain_begun(tracker: &TaskTracker) -> anyhow::Result<()> {
    tokio::time::timeout(LIMIT, async {
        while !tracker.is_closed() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn finish_captures_answer_that_ends_during_the_drain_is_recorded_whole() -> anyhow::Result<()>
{
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut store = RequestStore::new(RetentionPolicy::default());
    store.set_persist(handle.clone());
    let store = Arc::new(RwLock::new(store));
    let tracker = TaskTracker::new();
    let ends_in_time = Stream::start(&store, &handle, &tracker).await;
    ends_in_time.says("Hello").await?;

    let finishing = tokio::spawn({
        let (store, tracker) = (store.clone(), tracker.clone());
        async move { finish_captures(&store, tracker, LIMIT).await }
    });
    drain_begun(&tracker).await?;
    ends_in_time.says(", world").await?;
    ends_in_time.ends().await?;

    assert_eq!(finishing.await?, DrainOutcome::Completed);
    assert_eq!(
        recorded(&handle, ends_in_time.id).await?,
        ("complete".to_owned(), Some("Hello, world".to_owned()))
    );
    Ok(())
}

#[tokio::test]
async fn finish_captures_answer_still_open_after_the_drain_is_recorded_as_cut_off()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut store = RequestStore::new(RetentionPolicy::default());
    store.set_persist(handle.clone());
    let store = Arc::new(RwLock::new(store));
    let tracker = TaskTracker::new();
    let still_open = Stream::start(&store, &handle, &tracker).await;

    let outcome = finish_captures(&store, tracker, Duration::from_millis(50)).await;

    assert_eq!(
        outcome,
        DrainOutcome::TimedOut {
            unfinished_tasks: 1
        }
    );
    assert_eq!(
        recorded(&handle, still_open.id).await?,
        ("error".to_owned(), None)
    );
    drop(still_open);
    Ok(())
}

#[tokio::test]
async fn finish_captures_held_request_is_written_before_the_drain_waits() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let mut store = RequestStore::new(RetentionPolicy::default());
    store.set_persist(handle.clone());
    let store = Arc::new(RwLock::new(store));
    let mut held = make_test_request(None, &uuid::Uuid::new_v4().to_string());
    held.id = RequestId::from_raw(u64::try_from(handle.reserve_request_id().await?)?);
    held.completed_at = Some(chrono::Utc::now());
    let id = held.id;
    handle.hold_request_row(id);
    RequestStore::hold_for_dispatch(&store, held).await;
    let tracker = TaskTracker::new();
    let waits_for_it = tracker.spawn({
        let handle = handle.clone();
        async move { handle.wait_for_request_row(id, LIMIT).await }
    });

    finish_captures(&store, tracker, LIMIT).await;

    assert!(matches!(waits_for_it.await?, RowState::Written(_)));
    Ok(())
}
