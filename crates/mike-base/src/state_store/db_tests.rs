use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use super::queue::WriteQueue;
use super::rows::{MemoKind, RowKey, RowValue};
use super::session::{Read, SessionMemos};
use super::writer::{self, StateSink};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::{BootRow, PgStateSink};
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

async fn connect() -> anyhow::Result<(PersistHandle, TestDbHandle)> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    Ok((db.persist().await?, db))
}

fn accepting() -> Arc<WriteQueue> {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    queue
}

fn sink(persist: &PersistHandle) -> PgStateSink {
    PgStateSink {
        persist: persist.clone(),
        machine: Uuid::new_v4(),
    }
}

fn memos_over(persist: &PersistHandle, queue: Arc<WriteQueue>) -> SessionMemos {
    let memos = SessionMemos::new(64, 8, queue);
    memos.install_source(Arc::new(persist.clone()));
    memos
}

fn memo_key(session: Uuid, subkey: &str) -> RowKey {
    RowKey::SessionMemo {
        session,
        kind: MemoKind::LessonScore,
        subkey: subkey.to_owned(),
    }
}

fn json(value: serde_json::Value) -> RowValue {
    RowValue::Json {
        value,
        expires_at: None,
    }
}

const PRIME: Duration = Duration::from_secs(5);

#[tokio::test]
async fn accepted_write_survives_reopen() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let queue = accepting();
    let uuid = Uuid::new_v4();
    let session = uuid.to_string();
    assert!(persist.load_session_state(uuid).await?.memos.is_empty());
    sink(&persist)
        .write(
            super::rows::Table::SessionMemos,
            &[(memo_key(uuid, "direct"), json(serde_json::json!(1)))],
        )
        .await?;
    let before = memos_over(&persist, queue.clone());
    assert!(before.prime(&session, PRIME).await.known());
    before.put(&session, MemoKind::LessonScore, "7", 0.5_f32, None);
    writer::flush_once(&queue, &sink(&persist), false).await;
    assert!(queue.is_empty());

    let reopened = memos_over(&persist, accepting());
    assert_eq!(
        reopened.get::<f32>(&session, MemoKind::LessonScore, "7"),
        Read::Unknown
    );
    assert!(reopened.prime(&session, PRIME).await.known());
    assert_eq!(
        reopened.get::<f32>(&session, MemoKind::LessonScore, "7"),
        Read::Known(Some(Arc::new(0.5)))
    );
    assert_eq!(
        reopened.get::<i64>(&session, MemoKind::LessonScore, "direct"),
        Read::Known(Some(Arc::new(1)))
    );
    Ok(())
}

#[tokio::test]
async fn shutdown_flush_saves_dirty_keys_and_records_unsaved() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let queue = accepting();
    let session = Uuid::new_v4();
    queue.put(memo_key(session, "1"), json(serde_json::json!(0.25)));
    let cancel = tokio_util::sync::CancellationToken::new();
    let running = tokio::spawn(writer::run(
        queue.clone(),
        Arc::new(sink(&persist)),
        cancel.clone(),
    ));
    cancel.cancel();
    assert_eq!(running.await?, 0);
    let saved = persist.load_session_state(session).await?;
    assert_eq!(saved.memos.len(), 1);

    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(persist.pool(), machine).await?;
    let boot_id = persist
        .insert_boot(&BootRow {
            machine_uuid: machine,
            instance_id: "test".to_owned(),
            boot_generation: Uuid::new_v4(),
            build_version: "0".to_owned(),
            build_sha: "sha".to_owned(),
            build_committed_at: None,
            migration_version: None,
            db_tier: "shared",
            open_links: serde_json::json!([]),
            boot_load_ms: 1,
        })
        .await?;
    let (closed, _closed_db) = connect().await?;
    closed.pool.close().await;
    let stuck = accepting();
    stuck.put(memo_key(session, "2"), json(serde_json::json!(0.75)));
    tokio::time::pause();
    let unsaved = writer::flush_at_shutdown(&stuck, &sink(&closed)).await;
    tokio::time::resume();
    assert_eq!(unsaved, 1);
    assert_eq!(super::health::unrecorded_state_writes(), 1);
    stuck.put(memo_key(session, "3"), json(serde_json::json!(0.5)));
    assert!(stuck.is_empty());
    assert_eq!(super::health::unrecorded_state_writes(), 2);
    persist.record_boot_stop(boot_id, unsaved).await?;
    let recorded: Option<i32> =
        sqlx::query_scalar("SELECT unsaved_at_stop FROM state.boots WHERE id = $1")
            .bind(boot_id)
            .fetch_one(&persist.pool)
            .await?;
    assert_eq!(recorded, Some(1));
    Ok(())
}

#[tokio::test]
async fn transient_error_given_up_after_30_minutes_is_counted() -> anyhow::Result<()> {
    let (closed, _closed_db) = connect().await?;
    closed.pool.close().await;
    let queue = accepting();
    queue.put(memo_key(Uuid::new_v4(), "1"), json(serde_json::json!(1)));
    tokio::time::pause();
    let sink = sink(&closed);
    writer::flush_once(&queue, &sink, false).await;
    assert_eq!(queue.len(), 1);
    assert_eq!(super::health::unrecorded_state_writes(), 0);
    let mut waited = Duration::ZERO;
    while !queue.is_empty() && waited < Duration::from_secs(40 * 60) {
        tokio::time::advance(writer::MAX_RETRY).await;
        waited += writer::MAX_RETRY;
        writer::flush_once(&queue, &sink, false).await;
    }
    assert!(queue.is_empty());
    assert!(waited >= writer::GIVE_UP_AFTER);
    assert!(waited < writer::GIVE_UP_AFTER + 2 * writer::MAX_RETRY);
    assert_eq!(super::health::unrecorded_state_writes(), 1);
    Ok(())
}

#[tokio::test]
async fn check_violation_is_counted_at_once() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let queue = accepting();
    queue.put(
        RowKey::WorkerMemo {
            worker: "not_a_worker".to_owned(),
            key: "k".to_owned(),
        },
        json(serde_json::json!(1)),
    );
    queue.put(
        RowKey::WorkerMemo {
            worker: "supply_verdict".to_owned(),
            key: "standing_covered".to_owned(),
        },
        json(serde_json::json!("2026-12-08T00:00:00Z")),
    );
    writer::flush_once(&queue, &sink(&persist), false).await;
    assert!(queue.is_empty());
    assert_eq!(super::health::unrecorded_state_writes(), 1);
    assert!(
        persist
            .load_worker_memo("supply_verdict", "standing_covered")
            .await?
            .is_some()
    );
    Ok(())
}

#[tokio::test]
async fn one_bad_row_does_not_drop_its_batch() -> anyhow::Result<()> {
    let (persist, _db) = connect().await?;
    let queue = accepting();
    let session = Uuid::new_v4();
    for n in 0..9 {
        queue.put(
            memo_key(session, &format!("good-{n}")),
            json(serde_json::json!(n)),
        );
    }
    queue.put(memo_key(session, "bad\0row"), json(serde_json::json!(9)));
    let counted = CountingSink {
        inner: sink(&persist),
        statements: std::sync::atomic::AtomicUsize::new(0),
    };
    writer::flush_once(&queue, &counted, false).await;
    assert!(queue.is_empty());
    let saved = persist.load_session_state(session).await?;
    assert_eq!(saved.memos.len(), 9);
    assert!(
        saved
            .memos
            .iter()
            .all(|row| row.subkey.starts_with("good-"))
    );
    assert_eq!(super::health::unrecorded_state_writes(), 1);
    assert!(counted.statements.load(std::sync::atomic::Ordering::SeqCst) <= 2 * 4 + 1);
    Ok(())
}

struct CountingSink {
    inner: PgStateSink,
    statements: std::sync::atomic::AtomicUsize,
}

impl StateSink for CountingSink {
    fn write<'a>(
        &'a self,
        table: super::rows::Table,
        rows: &'a [(RowKey, RowValue)],
    ) -> futures::future::BoxFuture<'a, Result<(), crate::store::persistence::PersistError>> {
        self.statements
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.write(table, rows)
    }
}
