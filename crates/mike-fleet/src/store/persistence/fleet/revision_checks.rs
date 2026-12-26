use chrono::{DateTime, Utc};

use super::tree::ChangedPathRow;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionCheckRow {
    pub id: i64,
    pub run_id: String,
    pub command: String,
    pub began_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub verified: bool,
    pub commit_sha: Option<String>,
    pub output_tail: String,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn revision_checks(
        self,
        run_id: &str,
        since: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<RevisionCheckRow>, PersistError> {
        crate::metrics::time_db("launch_revision_checks", async move {
            Ok(sqlx::query_file_as!(
                RevisionCheckRow,
                "src/store/persistence/fleet/revision_checks.sql",
                run_id,
                since,
                limit,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn edits_of_paths(
        self,
        run_id: &str,
        paths: &[String],
    ) -> Result<Vec<ChangedPathRow>, PersistError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("launch_edits_of_paths", async move {
            Ok(sqlx::query_file_as!(
                ChangedPathRow,
                "src/store/persistence/fleet/edits_of_paths.sql",
                run_id,
                paths,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
