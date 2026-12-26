use std::collections::BTreeSet;

use sqlx::{Connection as _, PgConnection};

use super::second_judge::SOURCE;
use crate::store::persistence::{PersistError, PersistHandle};

pub struct Claim {
    connection: PgConnection,
    calls: BTreeSet<i64>,
}

impl Claim {
    pub async fn take(persist: &PersistHandle, calls: &[i64]) -> Result<Self, PersistError> {
        let options = persist.pool().connect_options();
        let mut connection = PgConnection::connect_with(&options).await?;
        let locked = sqlx::query_scalar!(
            r#"SELECT c.id AS "id!" FROM unnest($1::bigint[]) AS c(id)
                WHERE pg_try_advisory_lock(hashtextextended('mike:second_answer:' || c.id::text, 0))"#,
            calls,
        )
        .fetch_all(&mut connection)
        .await?;
        let unanswered = sqlx::query_scalar!(
            r#"SELECT c.id AS "id!" FROM unnest($1::bigint[]) AS c(id)
                WHERE NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                                   WHERE o.record_id = c.id AND o.label_source = $2)"#,
            &locked,
            SOURCE,
        )
        .fetch_all(&mut connection)
        .await?;
        Ok(Self {
            connection,
            calls: unanswered.into_iter().collect(),
        })
    }

    pub fn holds(&self, call: i64) -> bool {
        self.calls.contains(&call)
    }

    pub async fn release(self) {
        if let Err(error) = self.connection.close().await {
            tracing::debug!(%error, "decision_labels: the claim's connection did not close cleanly");
        }
    }
}
