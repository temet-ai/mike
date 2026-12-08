use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use chrono::{TimeDelta, Utc};
use futures::future::BoxFuture;
use uuid::Uuid;

use super::{MemoRow, MemoSource, Read, SessionMemos, SessionRows};
use crate::state_store::queue::WriteQueue;
use crate::state_store::rows::MemoKind;
use crate::store::persistence::PersistError;

#[derive(Default)]
struct Rows {
    by_session: HashMap<Uuid, SessionRows>,
    loads: AtomicUsize,
    replay_for_all: bool,
}

impl MemoSource for Rows {
    fn load_session(&self, session: Uuid) -> BoxFuture<'_, Result<SessionRows, PersistError>> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        let mut rows = self.by_session.get(&session).cloned().unwrap_or_default();
        if self.replay_for_all {
            rows.memos.push(row(
                session,
                MemoKind::FilterReplay,
                "",
                serde_json::json!("bytes"),
            ));
        }
        Box::pin(async move { Ok(rows) })
    }
}

fn row(session: Uuid, kind: MemoKind, subkey: &str, value: serde_json::Value) -> MemoRow {
    MemoRow {
        session: session.to_string(),
        kind,
        subkey: subkey.to_owned(),
        value,
        expires_at: None,
    }
}

fn memos(capacity: usize, replays: usize, source: Rows) -> (SessionMemos, Arc<Rows>) {
    let memos = SessionMemos::new(capacity, replays, Arc::new(WriteQueue::default()));
    let source = Arc::new(source);
    memos.install_source(source.clone());
    (memos, source)
}

const BUDGET: Duration = Duration::from_millis(50);

#[tokio::test]
async fn evicted_session_reads_unknown_and_is_primed_again() {
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let mut rows = Rows::default();
    rows.by_session.insert(
        first,
        SessionRows {
            memos: vec![row(first, MemoKind::Wake, "steerer", serde_json::json!(1))],
            held: Default::default(),
        },
    );
    let (memos, source) = memos(1, 4, rows);
    let first = first.to_string();
    assert!(memos.prime(&first, BUDGET).await.known());
    assert_eq!(
        memos.get::<i64>(&first, MemoKind::Wake, "steerer"),
        Read::Known(Some(Arc::new(1)))
    );
    assert!(memos.prime(&second.to_string(), BUDGET).await.known());
    assert_eq!(
        memos.get::<i64>(&first, MemoKind::Wake, "steerer"),
        Read::Unknown
    );
    assert!(!memos.is_known(&first));
    assert!(memos.prime(&first, BUDGET).await.known());
    assert_eq!(
        memos.get::<i64>(&first, MemoKind::Wake, "steerer"),
        Read::Known(Some(Arc::new(1)))
    );
    assert_eq!(source.loads.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn evicted_session_keeps_pending_client_take() {
    let (memos, _) = memos(1, 4, Rows::default());
    let take = Uuid::new_v4().to_string();
    memos.put(
        &take,
        MemoKind::ClientTake,
        "t1",
        "pending".to_owned(),
        None,
    );
    memos.put(&take, MemoKind::Wake, "steerer", 5_i64, None);
    assert!(
        memos
            .prime(&Uuid::new_v4().to_string(), BUDGET)
            .await
            .known()
    );
    assert_eq!(
        memos.get::<i64>(&take, MemoKind::Wake, "steerer"),
        Read::Unknown
    );
    assert_eq!(
        memos.get::<String>(&take, MemoKind::ClientTake, "t1"),
        Read::Known(Some(Arc::new("pending".to_owned())))
    );
    assert_eq!(
        memos.get::<String>(&take, MemoKind::ClientTake, "other"),
        Read::Known(None)
    );
}

#[tokio::test]
async fn expired_memo_leaves_memory() {
    let (memos, _) = memos(8, 4, Rows::default());
    let session = Uuid::new_v4().to_string();
    assert!(memos.prime(&session, BUDGET).await.known());
    let now = Utc::now();
    memos.put(
        &session,
        MemoKind::Wake,
        "gone",
        1_i64,
        Some(now - TimeDelta::seconds(1)),
    );
    memos.put(
        &session,
        MemoKind::Wake,
        "kept",
        2_i64,
        Some(now + TimeDelta::hours(1)),
    );
    assert_eq!(memos.memo_count(), 2);
    memos.drop_expired(now);
    assert_eq!(memos.memo_count(), 1);
    assert_eq!(
        memos.get::<i64>(&session, MemoKind::Wake, "gone"),
        Read::Known(None)
    );
    assert_eq!(
        memos.get::<i64>(&session, MemoKind::Wake, "kept"),
        Read::Known(Some(Arc::new(2)))
    );
}

#[tokio::test]
async fn filter_replay_cap_keeps_256_and_reprimes_the_rest() {
    let rows = Rows {
        replay_for_all: true,
        ..Rows::default()
    };
    let (memos, source) = memos(16_384, 256, rows);
    let sessions: Vec<String> = (0..300).map(|_| Uuid::new_v4().to_string()).collect();
    for session in &sessions {
        assert!(memos.prime(session, BUDGET).await.known());
    }
    assert_eq!(memos.memo_count(), 256);
    let pushed_out = &sessions[0];
    assert!(!memos.is_known(pushed_out));
    assert_eq!(
        memos.get::<String>(pushed_out, MemoKind::FilterReplay, ""),
        Read::Unknown
    );
    assert!(memos.is_known(&sessions[299]));
    assert!(memos.prime(pushed_out, BUDGET).await.known());
    assert_eq!(
        memos.get::<String>(pushed_out, MemoKind::FilterReplay, ""),
        Read::Known(Some(Arc::new("bytes".to_owned())))
    );
    assert_eq!(memos.memo_count(), 256);
    assert_eq!(source.loads.load(Ordering::SeqCst), 301);
}

#[tokio::test]
async fn stalled_prime_reads_unknown_and_a_put_made_before_the_prime_wins() {
    let session = Uuid::new_v4();
    let mut rows = Rows::default();
    rows.by_session.insert(
        session,
        SessionRows {
            memos: vec![row(
                session,
                MemoKind::NoticesSeen,
                "",
                serde_json::json!("old"),
            )],
            held: Default::default(),
        },
    );
    let (memos, _) = memos(8, 4, rows);
    let session = session.to_string();
    assert_eq!(
        memos.get::<String>(&session, MemoKind::NoticesSeen, ""),
        Read::Unknown
    );
    memos.put(&session, MemoKind::NoticesSeen, "", "new".to_owned(), None);
    assert!(memos.prime(&session, BUDGET).await.known());
    assert_eq!(
        memos.get::<String>(&session, MemoKind::NoticesSeen, ""),
        Read::Known(Some(Arc::new("new".to_owned())))
    );
}

#[test]
fn without_a_source_every_session_reads_known() {
    let memos = SessionMemos::new(8, 4, Arc::new(WriteQueue::default()));
    let session = Uuid::new_v4().to_string();
    assert!(memos.is_known(&session));
    assert_eq!(
        memos.get::<i64>(&session, MemoKind::Wake, "x"),
        Read::Known(None)
    );
}
