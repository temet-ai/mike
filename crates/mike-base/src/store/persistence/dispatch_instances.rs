use super::session_tree::{SightedVia, admit};
use super::{PersistError, PersistHandle};

impl PersistHandle {
    pub async fn create_instances_for_dispatches(
        &self,
        session_id: &str,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("create_instances_for_dispatches", async {
            let session_db_id: i64 = self
                .cached_session_or_ensure(session_id, self.admit_dispatch_session(session_id))
                .await?;

            sqlx::query_file!(
                "src/store/persistence/dispatch_instances/create_for_session.sql",
                session_db_id,
            )
            .fetch_one(&self.pool)
            .await?;

            Ok(())
        })
        .await
    }

    async fn admit_dispatch_session(&self, session_id: &str) -> Result<i64, PersistError> {
        let sighting = self.sighting_of(session_id, SightedVia::Dispatch)?;
        let mut conn = self.pool.acquire().await?;
        Ok(admit(&mut conn, &sighting).await?.session_id)
    }
}
