use super::super::PersistError;
use super::{EntryClose, NewDossierEntry, PromiseSpan};

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn insert_dossier_entries(
        self,
        entries: &[NewDossierEntry],
    ) -> Result<u64, PersistError> {
        if entries.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::to_value(entries)?;
        crate::metrics::time_db("insert_dossier_entries", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/dossier_entries/insert_entries.sql",
                payload,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn close_dossier_entries(self, closes: &[EntryClose]) -> Result<u64, PersistError> {
        if closes.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::to_value(closes)?;
        crate::metrics::time_db("close_dossier_entries", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/dossier_entries/close_entries.sql",
                payload,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn set_promise_spans(self, spans: &[PromiseSpan]) -> Result<u64, PersistError> {
        if spans.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::to_value(spans)?;
        crate::metrics::time_db("set_promise_spans", async move {
            let done = sqlx::query_file!(
                "src/store/persistence/dossier_entries/set_promise_spans.sql",
                payload,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn settle_directives(
        self,
        directives: &[NewDossierEntry],
    ) -> Result<u64, PersistError> {
        if directives.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::to_value(directives)?;
        crate::metrics::time_db("settle_directives", async move {
            let done = sqlx::query(include_str!("settle_directives.sql"))
                .bind(payload)
                .execute(&self.pool)
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn supersede_directives(self, session_ids: &[i64]) -> Result<u64, PersistError> {
        if session_ids.is_empty() {
            return Ok(0);
        }
        crate::metrics::time_db("supersede_directives", async move {
            let done = sqlx::query(include_str!("supersede_directives.sql"))
                .bind(session_ids)
                .execute(&self.pool)
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn follow_the_author_of_directives(
        self,
        session_ids: Option<&[i64]>,
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("follow_the_author_of_directives", async move {
            Ok(
                sqlx::query_scalar::<_, i64>(include_str!("directives_by_author.sql"))
                    .bind(session_ids)
                    .bind(limit)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn expire_unsupported_directive_proposals(
        self,
        min_sessions: i64,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("expire_unsupported_directive_proposals", async move {
            let done = sqlx::query(include_str!("expire_unsupported_proposals.sql"))
                .bind(min_sessions)
                .execute(&self.pool)
                .await?;
            Ok(done.rows_affected())
        })
        .await
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct EntryCountRow {
    pub kind: String,
    pub class: Option<String>,
    pub polarity: Option<String>,
    pub status: String,
    pub registry_coverage: Option<bool>,
    pub entries: i64,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn count_dossier_entries_since(
        self,
        since: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<EntryCountRow>, PersistError> {
        crate::metrics::time_db("count_dossier_entries_since", async move {
            let rows = sqlx::query_file_as!(
                EntryCountRow,
                "src/store/persistence/dossier_entries/entry_counts.sql",
                since,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}
