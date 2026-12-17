use super::{PersistError, PersistHandle};
use crate::location_work::Subject;
use crate::scoped_work::Executor;
use serde_json::Value;
use uuid::Uuid;

mod catalog;
mod commit;

pub(crate) type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

#[derive(sqlx::FromRow, Debug)]
pub(crate) struct Claim {
    pub id: i64,
    pub machine_uuid: Uuid,
    pub location_uuid: Option<Uuid>,
    pub source_uuid: Option<Uuid>,
    pub purpose: String,
    pub pending: i64,
    pub spec_version: i64,
    pub fence: i64,
    pub boot_id: i64,
    pub reason: String,
    pub checkout_cache: Value,
    pub dirty: Vec<String>,
    pub audit: bool,
    pub specification: Option<Value>,
    pub indexed_generation: Option<i64>,
    pub checkout: Option<String>,
    pub generation: Option<i64>,
    pub effective_root: Option<String>,
    pub scan_fingerprint: Option<String>,
    pub scan_fingerprint_generation: Option<i64>,
    pub last_failure_generation: Option<i64>,
    pub last_failure: Option<String>,
}

impl Claim {
    pub fn subject(&self) -> Subject {
        match (self.source_uuid, self.location_uuid) {
            (Some(id), _) => Subject::Source(id),
            (_, Some(id)) if self.purpose == "checkout" => Subject::Checkout(id),
            (_, Some(id)) => Subject::Catalog(id),
            _ => Subject::Machine(self.machine_uuid),
        }
    }

    pub async fn lock(&self, tx: &mut Tx<'_>) -> Result<(), PersistError> {
        if let Some(location) = self.location_uuid {
            sqlx::query("SELECT 1 FROM projects.locations WHERE location_uuid=$1 AND machine_uuid=$2 AND root_path=$3 FOR UPDATE")
            .bind(location).bind(self.machine_uuid).bind(&self.checkout).fetch_one(&mut **tx).await?;
        }
        if let Some(source) = self.source_uuid {
            sqlx::query(
                "SELECT 1 FROM memory.knowledge_sources WHERE source_uuid=$1 AND generation=$2
                AND collector IN ('builtin','declaration') FOR UPDATE",
            )
            .bind(source)
            .bind(self.generation)
            .fetch_one(&mut **tx)
            .await?;
        }
        sqlx::query(
            "SELECT 1 FROM state.knowledge_work w JOIN state.boots b ON b.id=w.boot_id
            WHERE w.id=$1 AND w.fence=$2 AND w.boot_id=$3 AND w.machine_uuid=$4
            AND w.spec_version=$5 AND w.expires_at>clock_timestamp() AND NOT w.retired
            AND b.machine_uuid=w.machine_uuid AND b.stopped_at IS NULL FOR UPDATE OF w",
        )
        .bind(self.id)
        .bind(self.fence)
        .bind(self.boot_id)
        .bind(self.machine_uuid)
        .bind(self.spec_version)
        .fetch_one(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn finish(&self, tx: &mut Tx<'_>, cost: Cost) -> Result<(), PersistError> {
        sqlx::query(
            "UPDATE state.knowledge_work SET processed=$2, attempts=0, expires_at=NULL,
          verified_at=now(), last_error=NULL, indexed_generation=$3,
          dirty=CASE WHEN pending=$2 THEN '{}' ELSE dirty END,
          body_bytes=body_bytes+$4, unchanged_bytes=unchanged_bytes+$5,
          files_checked=files_checked+$6,updates=updates+$7,
          audit_at=CASE WHEN $9 THEN now()+interval '24 hours' ELSE audit_at END,
          reconcile_at=now()+interval '15 minutes',
          due_at=CASE WHEN pending>$2 THEN now() ELSE least(now()+interval '15 minutes',
               CASE WHEN NOT $9 THEN audit_at END) END
          WHERE id=$1 AND fence=$8 AND expires_at>clock_timestamp() RETURNING id",
        )
        .bind(self.id)
        .bind(self.pending)
        .bind(cost.generation)
        .bind(cost.bytes)
        .bind(cost.unchanged)
        .bind(cost.files)
        .bind(i64::from(cost.changed))
        .bind(self.fence)
        .bind(self.audit)
        .fetch_one(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn defer(&self, db: &PersistHandle, error: &str) -> Result<(), PersistError> {
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        self.record_failure(&mut tx, error).await?;
        self.retry(&mut tx, error).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn wait_for_root(
        &self,
        db: &PersistHandle,
        error: &str,
    ) -> Result<bool, PersistError> {
        let mut tx = db.pool().begin().await?;
        self.lock(&mut tx).await?;
        let parked = sqlx::query(
            "UPDATE state.knowledge_work SET expires_at=NULL, attempts=0, last_error=NULL,
                    reason='root_absent', due_at='infinity'
              WHERE id=$1 AND fence=$2 AND pending=$3 AND purpose='collect'
                AND expires_at>clock_timestamp()",
        )
        .bind(self.id)
        .bind(self.fence)
        .bind(self.pending)
        .execute(&mut *tx)
        .await?
        .rows_affected()
            == 1;
        if parked && !self.already_failed(error) {
            self.record_failure(&mut tx, error).await?;
        }
        tx.commit().await?;
        Ok(parked)
    }

    pub fn already_failed(&self, error: &str) -> bool {
        self.last_failure.as_deref() == Some(error)
            && self.last_failure_generation == self.generation
    }

    async fn record_failure(&self, tx: &mut Tx<'_>, error: &str) -> Result<(), PersistError> {
        let Some(source) = self.source_uuid else {
            return Ok(());
        };
        sqlx::query(
            "UPDATE memory.knowledge_sources SET last_failure=$2,last_failure_at=now(),
            last_failure_generation=generation WHERE source_uuid=$1",
        )
        .bind(source)
        .bind(error)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    async fn retry(&self, tx: &mut Tx<'_>, error: &str) -> Result<(), PersistError> {
        sqlx::query("UPDATE state.knowledge_work SET expires_at=NULL,last_error=$2,
            due_at=CASE WHEN pending>$3 THEN now() ELSE now()+interval '30 seconds' * (1 << least(attempts,7)) END,
            attempts=CASE WHEN pending>$3 THEN 0 ELSE attempts+1 END
            WHERE id=$1 AND fence=$4 AND expires_at>clock_timestamp() RETURNING id")
            .bind(self.id).bind(error).bind(self.pending).bind(self.fence).fetch_one(&mut **tx).await?;
        Ok(())
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Cost {
    pub generation: Option<i64>,
    pub bytes: i64,
    pub unchanged: i64,
    pub files: i64,
    pub changed: bool,
}

pub(crate) async fn start(db: &PersistHandle, machine: Uuid) -> Result<(), PersistError> {
    sqlx::query(
        "INSERT INTO state.knowledge_work(machine_uuid,purpose) VALUES ($1,'catalog')
        ON CONFLICT (machine_uuid,location_uuid,source_uuid,purpose) DO NOTHING",
    )
    .bind(machine)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub(crate) async fn claim(
    db: &PersistHandle,
    executor: Executor,
    limit: i64,
) -> Result<Vec<Claim>, PersistError> {
    Ok(sqlx::query_as(include_str!("claim.sql"))
        .bind(executor.machine)
        .bind(executor.boot_id)
        .bind(limit)
        .fetch_all(db.pool())
        .await?)
}

pub(crate) async fn enqueue(
    db: &PersistHandle,
    machine: Uuid,
    hints: Value,
) -> Result<(), PersistError> {
    sqlx::query(
        "UPDATE state.knowledge_work w SET pending=pending+1,
        due_at=CASE WHEN expires_at IS NOT NULL OR (purpose='collect' AND due_at='infinity')
                    THEN due_at ELSE now() END,
        attempts=0,reason=h.reason,
        dirty=(SELECT coalesce(array_agg(path ORDER BY n),'{}') FROM (
                 SELECT path,min(n) AS n FROM unnest(w.dirty || h.paths) WITH ORDINALITY u(path,n)
                 GROUP BY path ORDER BY n LIMIT 128) kept)
        FROM jsonb_to_recordset($2) h(id bigint, paths text[], reason text)
        WHERE w.machine_uuid=$1 AND w.id=h.id AND NOT retired",
    )
    .bind(machine)
    .bind(hints)
    .execute(db.pool())
    .await?;
    Ok(())
}

pub(crate) async fn resume(db: &PersistHandle, executor: Executor) -> Result<bool, PersistError> {
    let page = sqlx::query(
        "WITH page AS (
        SELECT id FROM state.knowledge_work
        WHERE machine_uuid=$1 AND NOT retired AND expires_at IS NULL AND pending=processed
          AND coalesce(verified_at,'-infinity'::timestamptz) <
             (SELECT started_at FROM state.boots WHERE id=$2 AND machine_uuid=$1 AND stopped_at IS NULL)
        ORDER BY coalesce(verified_at,'-infinity'::timestamptz),id LIMIT 32 FOR UPDATE SKIP LOCKED
    )
    UPDATE state.knowledge_work w SET due_at=least(w.due_at,now()),pending=pending+1,reason='restart'
    FROM page WHERE w.id=page.id",
    )
    .bind(executor.machine)
    .bind(executor.boot_id)
    .execute(db.pool())
    .await?;
    Ok(page.rows_affected() == 32)
}
