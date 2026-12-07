use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;

use super::{KeySource, StateRow, StateStore};
use crate::state_store::queue::WriteQueue;
use crate::state_store::rows::{RowKey, RowValue};
use crate::state_store::session::Read;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq)]
struct Cursor(i64);

impl StateRow<String> for Cursor {
    fn row(key: &String, value: Option<&Self>) -> Option<(RowKey, RowValue)> {
        let row = RowKey::WorkerMemo {
            worker: "supply_verdict".to_owned(),
            key: key.clone(),
        };
        Some((
            row,
            value.map_or(RowValue::Delete, |cursor| RowValue::Json {
                value: serde_json::json!(cursor.0),
                expires_at: None,
            }),
        ))
    }
}

struct Stalls;

impl KeySource<String, Cursor> for Stalls {
    fn load<'a>(&'a self, _key: &'a String) -> BoxFuture<'a, Result<Option<Cursor>, PersistError>> {
        Box::pin(std::future::pending())
    }
}

struct Answers;

impl KeySource<String, Cursor> for Answers {
    fn load<'a>(&'a self, _key: &'a String) -> BoxFuture<'a, Result<Option<Cursor>, PersistError>> {
        Box::pin(async { Ok(Some(Cursor(9))) })
    }
}

fn store(queue: Arc<WriteQueue>) -> StateStore<String, Cursor> {
    StateStore::with_queue("test", 4, queue)
}

#[test]
fn put_is_read_back_and_queued_for_the_writer() {
    let queue = Arc::new(WriteQueue::default());
    queue.set_accepting(true);
    let cursors = store(queue.clone());
    cursors.put("a".to_owned(), Cursor(1));
    assert_eq!(cursors.get(&"a".to_owned()), Read::Known(Some(Cursor(1))));
    assert_eq!(queue.len(), 1);
}

#[test]
fn a_complete_store_reads_a_miss_as_absent() {
    let cursors = store(Arc::new(WriteQueue::default()));
    cursors.install_source(Arc::new(Answers));
    assert_eq!(cursors.get(&"a".to_owned()), Read::Unknown);
    cursors.fill([("b".to_owned(), Cursor(2))], true);
    assert_eq!(cursors.get(&"a".to_owned()), Read::Known(None));
}

#[tokio::test(start_paused = true)]
async fn a_stalled_load_reads_unknown_and_is_not_cached() {
    let cursors = store(Arc::new(WriteQueue::default()));
    cursors.install_source(Arc::new(Stalls));
    let read = cursors
        .get_or_load(&"a".to_owned(), Duration::from_millis(2_000))
        .await;
    assert_eq!(read, Read::Unknown);
    cursors.install_source(Arc::new(Answers));
    let read = cursors
        .get_or_load(&"a".to_owned(), Duration::from_millis(2_000))
        .await;
    assert_eq!(read, Read::Known(Some(Cursor(9))));
}
