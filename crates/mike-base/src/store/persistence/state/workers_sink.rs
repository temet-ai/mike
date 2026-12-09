use uuid::Uuid;

use super::super::{PersistError, PersistHandle};
use super::workers::WorkerRow;
use crate::state_store::{RowKey, RowValue};

impl PersistHandle {
    pub(super) async fn write_worker_records(
        &self,
        machine: Uuid,
        rows: &[(RowKey, RowValue)],
    ) -> Result<(), PersistError> {
        let records: Vec<WorkerRow> = rows
            .iter()
            .filter_map(|(_, value)| match value {
                RowValue::Json { value, .. } => serde_json::from_value(value.clone()).ok(),
                _ => None,
            })
            .collect();
        self.upsert_worker_rows(machine, &records).await
    }
}
