pub mod health;
pub mod queue;
pub mod rows;
pub mod session;
pub mod store;
pub mod worker;
pub mod writer;

use std::time::Duration;

pub use health::{StateHealth, note_read_timeout};
pub use queue::{WriteQueue, queue};
pub use rows::{LinkRow, MemoKind, RowKey, RowValue, Table, WindowRow};
pub use session::{
    MemoRow, MemoSource, MemoView, Primed, Read, SessionMemos, SessionRows, session_memos,
};
pub use store::{KeySource, StateRow, StateStore};
pub use worker::{WorkerMemo, worker_memos};
pub use writer::StateSink;

pub const REQUEST_PRIME_BUDGET: Duration = Duration::from_millis(50);
pub const WORKER_READ_BUDGET: Duration = Duration::from_millis(2_000);

pub async fn prime_session(session: &str, budget: Duration) -> Primed {
    session_memos().prime(session, budget).await
}

#[cfg(test)]
mod db_tests;
#[cfg(test)]
mod reopen;
