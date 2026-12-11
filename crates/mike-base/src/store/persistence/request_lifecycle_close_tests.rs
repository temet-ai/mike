use std::sync::Arc;

use tokio::sync::RwLock;

use super::AbortCause;
use crate::store::RequestStore;
use crate::store::models::RequestId;
use crate::store::persistence::{PersistHandle, test_support};
use crate::store::tests::{make_test_request, small_policy};

async fn opened(store: &Arc<RwLock<RequestStore>>, session: &str) -> RequestId {
    let mut req = make_test_request(None, session);
    req.turn_origin = "primary".into();
    req.turn_type = "user_prompt".into();
    let id = RequestStore::capture_request_stub(store, &mut req, true).await;
    store.write().await.insert(req);
    id
}

async fn error_messages(handle: &PersistHandle, id: RequestId) -> anyhow::Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT message FROM requests.errors WHERE request_id = $1")
            .bind(id.as_u64() as i64)
            .fetch_all(&handle.pool)
            .await?,
    )
}

#[tokio::test]
async fn close_aborted_request_in_db_records_each_cause_in_one_row() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let mut store = RequestStore::new(small_policy(10));
    store.set_persist(handle.clone());
    let store = Arc::new(RwLock::new(store));
    let session = uuid::Uuid::new_v4().to_string();
    let cancelled = opened(&store, &session).await;
    let cut = opened(&store, &session).await;
    let failed = opened(&store, &session).await;

    RequestStore::close_aborted_request_in_db(&store, cancelled, AbortCause::ClientCancelled).await;
    RequestStore::close_aborted_request_in_db(&store, cut, AbortCause::StreamCutShort).await;
    RequestStore::close_aborted_request_in_db(&store, failed, AbortCause::UpstreamFailed).await;
    RequestStore::close_aborted_request_in_db(&store, cut, AbortCause::ClientCancelled).await;

    assert_eq!(
        error_messages(&handle, cancelled).await?,
        vec!["client cancelled"]
    );
    assert_eq!(error_messages(&handle, cut).await?, vec!["stream aborted"]);
    assert_eq!(
        error_messages(&handle, failed).await?,
        vec!["upstream failed before a response"]
    );
    db.cleanup().await?;
    Ok(())
}

#[test]
fn abort_cause_messages_are_distinct_per_cause() {
    let messages = [
        AbortCause::ClientCancelled.error_message(),
        AbortCause::UpstreamFailed.error_message(),
        AbortCause::StreamCutShort.error_message(),
        AbortCause::ProxyShutdown.error_message(),
    ];
    for (i, a) in messages.iter().enumerate() {
        for b in &messages[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
