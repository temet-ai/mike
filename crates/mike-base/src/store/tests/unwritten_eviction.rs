use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use bytes::Bytes;
use chrono::Utc;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::RwLock;

use super::{make_test_request, small_policy};
use crate::store::RequestStore;
use crate::store::models::{RequestId, RequestStatus};
use crate::store::persistence::pool_classes::PoolClasses;
use crate::store::persistence::test_support::{TEST_HOST_MACHINE, TestDb};
use crate::store::persistence::{HeldPolicy, PersistHandle, capture_retry};
use crate::store::request_completion::NonStreamingCompletion;
use crate::store::retention::RetentionPolicy;

const BUDGET: u64 = 1024;

fn gone_at_once() -> anyhow::Result<PersistHandle> {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(10))
        .connect_lazy("postgres://nobody@127.0.0.1:1/gone")?;
    let handle = PersistHandle::from_pools(PoolClasses::single(pool));
    handle.set_host_machine(TEST_HOST_MACHINE);
    Ok(handle)
}

fn store_on(handle: &PersistHandle) -> RequestStore {
    let mut store = RequestStore::new(RetentionPolicy {
        max_store_bytes: BUDGET,
        ..small_policy(100)
    });
    store.set_persist(handle.clone());
    store
}

fn finished_two_hours_after_it_was_sent(store: &mut RequestStore, id: RequestId) {
    let mut req = make_test_request(Some(id), &uuid::Uuid::new_v4().to_string());
    req.status = RequestStatus::Complete;
    req.created_at = Utc::now() - chrono::Duration::hours(2);
    store.insert(req);
    store.update(&id, |req| {
        req.response_body = Some(Bytes::from(vec![b' '; 4096]));
    });
}

#[tokio::test]
async fn buffered_answer_store_over_its_budget_is_recorded() -> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = test_db.acquire_shared().await?;
    let handle = db.persist().await?;
    let store = Arc::new(RwLock::new(store_on(&handle)));
    let mut still_open = make_test_request(None, &uuid::Uuid::new_v4().to_string());
    still_open.status = RequestStatus::Pending;
    still_open.request_body = Some(Bytes::from(vec![b' '; 4096]));
    RequestStore::capture_request_stub(&store, &mut still_open, true).await;
    store.write().await.insert(still_open);
    let mut req = make_test_request(None, &uuid::Uuid::new_v4().to_string());
    req.status = RequestStatus::Pending;
    RequestStore::capture_request_stub(&store, &mut req, true).await;
    let request_id = req.id;
    store.write().await.insert(req);

    RequestStore::complete_non_streaming(
        &store,
        NonStreamingCompletion {
            request_id,
            response_status: 200,
            response_headers: Vec::new(),
            response_body: Bytes::from_static(br#"{"content":[]}"#),
            response_text: String::new(),
            upstream_request_id: None,
        },
    )
    .await;

    let status: Option<String> = sqlx::query_scalar(
        "SELECT st.code FROM requests.requests r JOIN requests.statuses st ON st.id = r.status_id
          WHERE r.id = $1",
    )
    .bind(i64::try_from(request_id.as_u64())?)
    .fetch_optional(handle.pool())
    .await?;
    assert_eq!(status.as_deref(), Some("complete"));
    Ok(())
}

fn make_room_in_every_way(store: &mut RequestStore) {
    store.evict_to_byte_budget();
    store.evict_oldest();
    store.shed_to_target(u64::MAX);
    store.prune_before(Utc::now() - Duration::from_secs(3600));
}

#[tokio::test]
async fn eviction_answer_not_written_yet_is_kept() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let mut store = store_on(&handle);
    let id = RequestId::from_raw(81);
    handle.hold_request_row(id);
    finished_two_hours_after_it_was_sent(&mut store, id);

    make_room_in_every_way(&mut store);

    assert!(store.get(&id).is_some());
    Ok(())
}

#[tokio::test]
async fn eviction_answer_of_a_request_no_id_was_reserved_for_is_kept() -> anyhow::Result<()> {
    let handle = PersistHandle::unreachable_for_tests()?;
    let mut store = store_on(&handle);
    let id = RequestId::fallback();
    handle.hold_request_row(id);
    finished_two_hours_after_it_was_sent(&mut store, id);
    let req = store.get(&id).context("the entry was just inserted")?;
    capture_retry::defer(id, req, "no id could be reserved");

    make_room_in_every_way(&mut store);

    assert!(store.get(&id).is_some());
    Ok(())
}

#[tokio::test]
async fn eviction_answer_kept_by_its_retry_is_dropped() -> anyhow::Result<()> {
    let handle = gone_at_once()?;
    let mut store = store_on(&handle);
    let id = RequestId::from_raw(82);
    handle.hold_request_row(id);
    finished_two_hours_after_it_was_sent(&mut store, id);
    let req = store.get(&id).context("the entry was just inserted")?;
    capture_retry::record(handle.clone(), req.clone(), HeldPolicy::WriteNow).await;
    assert!(capture_retry::is_deferred(id));

    store.evict_to_byte_budget();

    assert!(store.get(&id).is_none());
    Ok(())
}
