use std::collections::HashSet;

use chrono::{DateTime, Utc};

use super::super::PersistError;
use super::DirectiveUnit;
use crate::session_state::SessionKind;

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn settled_directives(
        self,
        session_ids: &[i64],
    ) -> Result<HashSet<DirectiveUnit>, PersistError> {
        crate::metrics::time_db("settled_directives", async move {
            let rows = sqlx::query_file_as!(
                DirectiveUnit,
                "src/store/persistence/dossier_entries/settled_directives.sql",
                session_ids,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows.into_iter().collect())
        })
        .await
    }

    pub async fn sessions_with_an_undecided_directive(
        self,
        seen_since: DateTime<Utc>,
        kinds: &[SessionKind],
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        let kinds: Vec<String> = kinds.iter().map(|kind| kind.as_str().to_owned()).collect();
        crate::metrics::time_db("sessions_with_an_undecided_directive", async move {
            Ok(
                sqlx::query_scalar::<_, i64>(include_str!("undecided_directive_sessions.sql"))
                    .bind(seen_since)
                    .bind(&kinds)
                    .bind(limit)
                    .bind(crate::dossier::directive_point::POINT)
                    .fetch_all(&self.pool)
                    .await?,
            )
        })
        .await
    }

    pub async fn sessions_with_an_undecided_probe(
        self,
        seen_since: DateTime<Utc>,
        short_prompt_chars: i32,
        limit: i64,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("sessions_with_an_undecided_probe", async move {
            Ok(sqlx::query_file_scalar!(
                "src/store/persistence/dossier_entries/undecided_probe_sessions.sql",
                seen_since,
                short_prompt_chars,
                limit,
                crate::dossier::probe_point::POINT,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }
}
