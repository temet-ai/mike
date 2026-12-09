use std::sync::{Arc, LazyLock};

use futures::future::BoxFuture;

use super::rows::{RowKey, RowValue};
use super::store::{KeySource, StateRow, StateStore};
use crate::store::persistence::{PersistError, PersistHandle};

pub type WorkerKey = (String, String);

#[derive(Debug, Clone, PartialEq)]
pub struct WorkerMemo(pub serde_json::Value);

impl StateRow<WorkerKey> for WorkerMemo {
    fn row(key: &WorkerKey, value: Option<&Self>) -> Option<(RowKey, RowValue)> {
        let row = RowKey::WorkerMemo {
            worker: key.0.clone(),
            key: key.1.clone(),
        };
        let value = value.map_or(RowValue::Delete, |memo| RowValue::Json {
            value: memo.0.clone(),
            expires_at: None,
        });
        Some((row, value))
    }
}

static WORKER_MEMOS: LazyLock<StateStore<WorkerKey, WorkerMemo>> =
    LazyLock::new(|| StateStore::new("worker_memos", 1_024));

pub fn worker_memos() -> &'static StateStore<WorkerKey, WorkerMemo> {
    &WORKER_MEMOS
}

struct PgWorkerMemos(PersistHandle);

impl KeySource<WorkerKey, WorkerMemo> for PgWorkerMemos {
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

pub fn install_worker_source(persist: PersistHandle) {
    worker_memos().install_source(Arc::new(PgWorkerMemos(persist)));
}
