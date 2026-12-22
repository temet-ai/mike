use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::store::RequestStore;
use crate::store::models::{RequestId, RequestStatus, ThreadKind, ThreadLink};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::workspace::RegisterWorkspaceSession;
use crate::store::tests::{make_test_request, small_policy};

struct Held {
    fx: Fixture,
    store: Arc<RwLock<RequestStore>>,
}

async fn held_store(wait: Duration) -> anyhow::Result<Held> {
    let fx = Fixture::new().await?;
    fx.handle.hold_unplaced_requests(wait);
    let mut store = RequestStore::new(small_policy(10));
    store.set_persist(fx.handle.clone());
    Ok(Held {
        fx,
        store: Arc::new(RwLock::new(store)),
    })
}

async fn held_count(store: &Arc<RwLock<RequestStore>>, session_id: &str) -> usize {
    store
        .read()
        .await
        .held_for_placement
        .get(session_id)
        .map_or(0, |hold| hold.rows.len() + hold.releasing)
}

async fn finished(
    held: &Held,
    session: &str,
    predecessor: Option<RequestId>,
) -> anyhow::Result<RequestId> {
    let mut req = make_test_request(None, session);
    req.request_headers.push((
        "user-agent".to_string(),
        "claude-cli/2.1.337 (external, cli)".to_string(),
    ));
    let is_new = held.store.read().await.session_is_new(session);
    let id = RequestStore::capture_request_stub(&held.store, &mut req, is_new).await;
    req.thread = predecessor.map(|predecessor| ThreadLink {
        kind: ThreadKind::Continue,
        previous_message_id: None,
        predecessor: Some(predecessor),
        predecessor_instance: None,
    });
    req.status = RequestStatus::Complete;
    req.completed_at = Some(Utc::now());
    held.store.write().await.insert(req);
    Ok(id)
}

async fn written_in_order(handle: &PersistHandle, session: &str) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT r.id FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1::uuid
          ORDER BY r.xmin::text::bigint",
    )
    .bind(session)
    .fetch_all(handle.pool())
    .await?)
}

async fn projects_of(handle: &PersistHandle, session: &str) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT r.project_id FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1::uuid",
    )
    .bind(session)
    .fetch_all(handle.pool())
    .await?)
}

async fn until_written_and_released(
    held: &Held,
    session: &str,
    count: usize,
) -> anyhow::Result<Vec<i64>> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let rows = written_in_order(&held.fx.handle, session).await?;
            if rows.len() >= count && held_count(&held.store, session).await == 0 {
                return anyhow::Ok(rows);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("requests did not finish writing and releasing their hold"))?
}

fn ids(ids: &[RequestId]) -> Vec<i64> {
    ids.iter().map(|id| id.as_u64() as i64).collect()
}

#[tokio::test]
async fn held_for_placement_rows_written_in_order_when_session_is_placed() -> anyhow::Result<()> {
    let held = held_store(Duration::from_secs(60)).await?;
    let project = held.fx.project("waiter/repo").await?;
    held.fx
        .location(project, &held.fx.root("waiter/repo"))
        .await?;
    let session = Uuid::new_v4();
    let key = session.to_string();

    let first = finished(&held, &key, None).await?;
    RequestStore::snapshot_terminal(&held.store, first).await;
    let second = finished(&held, &key, Some(first)).await?;
    tokio::time::timeout(
        Duration::from_secs(5),
        RequestStore::snapshot_terminal(&held.store, second),
    )
    .await
    .map_err(|_| anyhow::anyhow!("the successor waited on its held predecessor"))?;

    assert_eq!(held_count(&held.store, &key).await, 2);
    assert!(written_in_order(&held.fx.handle, &key).await?.is_empty());

    let cwd = held.fx.root("waiter/repo");
    held.fx
        .handle
        .register_workspace_session(RegisterWorkspaceSession {
            session_uuid: session,
            project_path: None,
            cwd: &cwd,
            worktree: None,
            registered_via: "hook",
            intent: None,
            role: None,
            name: None,
            instructions: None,
            pid: None,
        })
        .await?;

    assert_eq!(
        until_written_and_released(&held, &key, 2).await?,
        ids(&[first, second])
    );
    assert_eq!(projects_of(&held.fx.handle, &key).await?, vec![project]);
    assert_eq!(held_count(&held.store, &key).await, 0);
    Ok(())
}

#[tokio::test]
async fn held_for_placement_rows_written_when_the_wait_ends() -> anyhow::Result<()> {
    let held = held_store(Duration::from_secs(60)).await?;
    let session = Uuid::new_v4();
    let key = session.to_string();

    let id = finished(&held, &key, None).await?;
    RequestStore::snapshot_terminal(&held.store, id).await;
    assert_eq!(held_count(&held.store, &key).await, 1);
    if let Some(hold) = held.store.write().await.held_for_placement.get_mut(&key) {
        hold.until = std::time::Instant::now();
    }
    drop(held.fx.handle.placing_session(session));

    assert_eq!(
        until_written_and_released(&held, &key, 1).await?,
        ids(&[id])
    );
    assert_eq!(
        projects_of(&held.fx.handle, &key).await?,
        vec![held.fx.sentinel]
    );
    Ok(())
}

#[tokio::test]
async fn held_for_placement_rows_written_at_shutdown() -> anyhow::Result<()> {
    let held = held_store(Duration::from_secs(60)).await?;
    let key = Uuid::new_v4().to_string();

    let id = finished(&held, &key, None).await?;
    RequestStore::snapshot_terminal(&held.store, id).await;
    assert_eq!(held_count(&held.store, &key).await, 1);
    RequestStore::write_open_requests_at_shutdown(&held.store).await;

    assert_eq!(written_in_order(&held.fx.handle, &key).await?, ids(&[id]));
    assert_eq!(held_count(&held.store, &key).await, 0);
    Ok(())
}
