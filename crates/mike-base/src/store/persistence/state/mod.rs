pub mod boots;
pub mod llm_links;
pub mod session_memos;
pub mod worker_memos;

use futures::future::BoxFuture;
use uuid::Uuid;

use super::{PersistError, PersistHandle};
use crate::state_store::{RowKey, RowValue, StateSink, Table};

pub use boots::BootRow;
pub use session_memos::BootMemos;

pub struct PgStateSink {
    pub persist: PersistHandle,
    pub machine: Uuid,
}

impl StateSink for PgStateSink {
    fn write<'a>(
        &'a self,
        table: Table,
        rows: &'a [(RowKey, RowValue)],
    ) -> BoxFuture<'a, Result<(), PersistError>> {
        Box::pin(async move {
            match table {
                Table::LlmLinks => self.persist.write_llm_links(self.machine, rows).await,
                Table::LimiterWindows => {
                    self.persist.write_limiter_windows(self.machine, rows).await
                }
                Table::SessionMemos => self.persist.write_session_memos(rows).await,
                Table::WorkerMemos => self.persist.write_worker_memos(rows).await,
            }
        })
    }
}
