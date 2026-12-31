pub mod actor_work;
pub mod boots;
pub mod dependencies;
pub mod expected;
pub mod freezes;
pub mod llm_links;
pub mod mike_now;
pub mod milestone_measures;
pub mod repeated_failures;
pub mod session_memos;
pub mod settings_in_force;
pub mod worker_memos;
pub mod workers;

#[cfg(test)]
mod actor_work_db_tests;
#[cfg(test)]
mod db_test_support;
#[cfg(test)]
mod freezes_db_tests;
#[cfg(test)]
mod mike_now_db_tests;
#[cfg(test)]
mod milestone_measures_db_tests;
#[cfg(test)]
mod settings_generation_db_tests;
#[cfg(test)]
mod worker_roles_db_tests;
#[cfg(test)]
mod workers_db_tests;
mod workers_sink;

use futures::future::BoxFuture;
use uuid::Uuid;

use super::{PersistError, PersistHandle};
use crate::state_store::{RowKey, RowValue, StateSink, Table};

pub use boots::{BootLive, BootRow};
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
                Table::Workers => self.persist.write_worker_records(self.machine, rows).await,
            }
        })
    }
}
