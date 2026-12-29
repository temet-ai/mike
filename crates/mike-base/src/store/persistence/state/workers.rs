use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::super::{PersistError, PersistHandle};
use crate::mike_state::failing::WorkerFailing;
use crate::worker_state::Refusal;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct WorkerRow {
    pub worker: String,
    pub role: Option<String>,
    pub boot_id: Option<i64>,
    pub cadence_kind: String,
    pub cadence_secs: Option<i32>,
    pub record_interval_secs: i32,
    pub lease_timeout_secs: Option<i32>,
    pub last_started_at: Option<DateTime<Utc>>,
    pub last_finished_at: Option<DateTime<Utc>>,
    pub last_outcome: Option<String>,
    pub last_skip: Option<String>,
    pub last_due: Option<String>,
    pub last_window_start: Option<DateTime<Utc>>,
    pub last_trigger: Option<String>,
    pub quiet_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub skip_detail: Option<String>,
    #[serde(default)]
    pub last_result: Option<serde_json::Value>,
    #[serde(default)]
    pub last_useful_at: Option<DateTime<Utc>>,
    #[serde(default)]
    #[sqlx(json)]
    pub failing: WorkerFailing,
}

impl WorkerRow {
    pub fn last_refusal(&self) -> Option<Refusal> {
        let skip = serde_json::Value::String(self.last_skip.clone()?);
        Some(Refusal {
            skip: serde_json::from_value(skip).ok()?,
            detail: self.skip_detail.clone(),
        })
    }

    pub fn clear_skip(&mut self) {
        self.last_skip = None;
        self.skip_detail = None;
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorkerFinish {
    pub worker: String,
    pub role: Option<String>,
    pub boot_id: Option<i64>,
    pub cadence_kind: String,
    pub cadence_secs: Option<i32>,
    pub record_interval_secs: i32,
    pub lease_timeout_secs: Option<i32>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: DateTime<Utc>,
    pub outcome: String,
    pub due: String,
    pub window_start: Option<DateTime<Utc>>,
    pub trigger: String,
    pub error: Option<String>,
    pub result: Option<serde_json::Value>,
    pub useful_at: Option<DateTime<Utc>>,
    pub failing: WorkerFailing,
    pub before_finished: Option<DateTime<Utc>>,
    pub before_window: Option<DateTime<Utc>>,
    pub seeded: bool,
}

pub type WorkerHourCounts = (String, DateTime<Utc>, i32, i32, i32, i32);

#[derive(sqlx::FromRow)]
struct MachineWorkerRow {
    machine_uuid: Uuid,
    #[sqlx(flatten)]
    row: WorkerRow,
}

const SELECT_WORKER: &str = r"SELECT machine_uuid, worker, role, boot_id, cadence_kind,
        cadence_secs, record_interval_secs, lease_timeout_secs, last_started_at, last_finished_at,
        last_outcome, last_skip, last_due, last_window_start, last_trigger, quiet_until,
        last_error, updated_at, skip_detail, last_result, last_useful_at, failing
   FROM state.workers
  WHERE machine_uuid = $1 AND worker = $2";

const SELECT_ALL_WORKERS: &str = r"SELECT machine_uuid, worker, role, boot_id, cadence_kind,
        cadence_secs, record_interval_secs, lease_timeout_secs, last_started_at, last_finished_at,
        last_outcome, last_skip, last_due, last_window_start, last_trigger, quiet_until,
        last_error, updated_at, skip_detail, last_result, last_useful_at, failing
   FROM state.workers
  ORDER BY machine_uuid, worker";

const UPSERT_WORKERS: &str = r"INSERT INTO state.workers AS w
        (machine_uuid, worker, role, boot_id, cadence_kind, cadence_secs, record_interval_secs,
         lease_timeout_secs, last_started_at, last_finished_at, last_outcome, last_skip, last_due,
         last_window_start, last_trigger, quiet_until, last_error, updated_at, skip_detail,
         last_result, last_useful_at, failing)
    SELECT $1, r.worker, r.role, r.boot_id, r.cadence_kind, r.cadence_secs, r.record_interval_secs,
           r.lease_timeout_secs, r.last_started_at, r.last_finished_at, r.last_outcome, r.last_skip,
           r.last_due, r.last_window_start, r.last_trigger, r.quiet_until, r.last_error,
           COALESCE(r.updated_at, now()), r.skip_detail, r.last_result, r.last_useful_at,
           COALESCE(r.failing, '{}'::jsonb)
      FROM jsonb_populate_recordset(NULL::state.workers, $2) r
    ON CONFLICT (machine_uuid, worker) DO UPDATE SET
        role = EXCLUDED.role,
        boot_id = EXCLUDED.boot_id,
        cadence_kind = EXCLUDED.cadence_kind,
        cadence_secs = EXCLUDED.cadence_secs,
        record_interval_secs = EXCLUDED.record_interval_secs,
        lease_timeout_secs = EXCLUDED.lease_timeout_secs,
        last_started_at = EXCLUDED.last_started_at,
        last_finished_at = GREATEST(w.last_finished_at, EXCLUDED.last_finished_at),
        last_outcome = EXCLUDED.last_outcome,
        last_skip = EXCLUDED.last_skip,
        last_due = CASE WHEN w.last_finished_at IS NULL
                             OR EXCLUDED.last_finished_at >= w.last_finished_at
                        THEN EXCLUDED.last_due ELSE w.last_due END,
        last_window_start = CASE WHEN w.last_finished_at IS NULL
                                      OR EXCLUDED.last_finished_at >= w.last_finished_at
                                 THEN EXCLUDED.last_window_start ELSE w.last_window_start END,
        last_trigger = CASE WHEN w.last_finished_at IS NULL
                                 OR EXCLUDED.last_finished_at >= w.last_finished_at
                            THEN EXCLUDED.last_trigger ELSE w.last_trigger END,
        quiet_until = EXCLUDED.quiet_until,
        last_error = EXCLUDED.last_error,
        updated_at = GREATEST(w.updated_at, EXCLUDED.updated_at),
        skip_detail = EXCLUDED.skip_detail,
        last_result = EXCLUDED.last_result,
        last_useful_at = GREATEST(w.last_useful_at, EXCLUDED.last_useful_at),
        failing = CASE WHEN w.last_finished_at IS NULL
                            OR EXCLUDED.last_finished_at >= w.last_finished_at
                       THEN EXCLUDED.failing ELSE w.failing END";

const FINISH_WORKER: &str = r"WITH finished AS (
        INSERT INTO state.workers AS w
            (machine_uuid, worker, role, boot_id, cadence_kind, cadence_secs, record_interval_secs,
             lease_timeout_secs, last_finished_at, last_outcome, last_due, last_window_start,
             last_trigger, last_error, updated_at, last_result, last_useful_at, failing)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, now(), $19, $20,
                $21)
        ON CONFLICT (machine_uuid, worker) DO UPDATE SET
            role = EXCLUDED.role,
            boot_id = EXCLUDED.boot_id,
            cadence_kind = EXCLUDED.cadence_kind,
            cadence_secs = EXCLUDED.cadence_secs,
            record_interval_secs = EXCLUDED.record_interval_secs,
            lease_timeout_secs = EXCLUDED.lease_timeout_secs,
            last_finished_at = GREATEST(w.last_finished_at, EXCLUDED.last_finished_at),
            last_outcome = EXCLUDED.last_outcome,
            last_skip = NULL,
            skip_detail = NULL,
            last_due = CASE WHEN w.last_finished_at IS NULL
                                 OR EXCLUDED.last_finished_at >= w.last_finished_at
                            THEN EXCLUDED.last_due ELSE w.last_due END,
            last_window_start = CASE WHEN w.last_finished_at IS NULL
                                          OR EXCLUDED.last_finished_at >= w.last_finished_at
                                     THEN EXCLUDED.last_window_start
                                     ELSE w.last_window_start END,
            last_trigger = CASE WHEN w.last_finished_at IS NULL
                                     OR EXCLUDED.last_finished_at >= w.last_finished_at
                                THEN EXCLUDED.last_trigger ELSE w.last_trigger END,
            last_error = EXCLUDED.last_error,
            last_result = EXCLUDED.last_result,
            last_useful_at = GREATEST(w.last_useful_at, EXCLUDED.last_useful_at),
            failing = CASE WHEN w.last_finished_at IS NULL
                                OR EXCLUDED.last_finished_at >= w.last_finished_at
                           THEN EXCLUDED.failing ELSE w.failing END,
            updated_at = now()
        RETURNING 1
    ),
    first_run AS (
        INSERT INTO state.worker_boot_runs
            (machine_uuid, worker, boot_id, first_run_at, first_finished_at, first_due,
             first_window_start, last_finished_before, last_window_before, seeded)
        SELECT $1, $2, $4, LEAST(COALESCE($18::timestamptz, $9), $9), $9, $11, $12, $15, $16,
               $17
         WHERE $4::bigint IS NOT NULL
        ON CONFLICT (machine_uuid, worker, boot_id) DO NOTHING
        RETURNING 1
    )
    SELECT EXISTS (SELECT 1 FROM first_run)
       AND EXISTS (SELECT 1 FROM finished)";

const ADD_WORKER_HOURS: &str = r"INSERT INTO state.worker_hours AS h
        (machine_uuid, worker, hour, runs, empty_runs, skips, failures)
    SELECT $1, u.worker, u.hour, sum(u.runs)::int, sum(u.empty_runs)::int, sum(u.skips)::int,
           sum(u.failures)::int
      FROM unnest($2::text[], $3::timestamptz[], $4::int[], $5::int[], $6::int[], $7::int[])
           AS u(worker, hour, runs, empty_runs, skips, failures)
     GROUP BY u.worker, u.hour
    ON CONFLICT (machine_uuid, worker, hour) DO UPDATE SET
        runs = h.runs + EXCLUDED.runs,
        empty_runs = h.empty_runs + EXCLUDED.empty_runs,
        skips = h.skips + EXCLUDED.skips,
        failures = h.failures + EXCLUDED.failures";

const PRUNE_WORKER_HISTORY: &str = r"WITH hours AS (
        DELETE FROM state.worker_hours WHERE machine_uuid = $1 AND hour < $2 RETURNING 1
    ),
    runs AS (
        DELETE FROM state.worker_boot_runs WHERE machine_uuid = $1 AND first_run_at < $2
        RETURNING 1
    )
    SELECT (SELECT count(*) FROM hours) + (SELECT count(*) FROM runs)";

impl PersistHandle {
    pub async fn load_worker_row(
        &self,
        machine: Uuid,
        worker: &str,
    ) -> Result<Option<WorkerRow>, PersistError> {
        crate::metrics::time_db("load_worker_row", async move {
            let row: Option<MachineWorkerRow> = sqlx::query_as(SELECT_WORKER)
                .bind(machine)
                .bind(worker)
                .fetch_optional(&self.pool)
                .await?;
            Ok(row.map(|r| r.row))
        })
        .await
    }

    pub async fn load_worker_rows_all(&self) -> Result<Vec<(Uuid, WorkerRow)>, PersistError> {
        crate::metrics::time_db("load_worker_rows_all", async move {
            let rows: Vec<MachineWorkerRow> = sqlx::query_as(SELECT_ALL_WORKERS)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows.into_iter().map(|r| (r.machine_uuid, r.row)).collect())
        })
        .await
    }

    pub async fn upsert_worker_rows(
        &self,
        machine: Uuid,
        rows: &[WorkerRow],
    ) -> Result<(), PersistError> {
        if rows.is_empty() {
            return Ok(());
        }
        let payload = serde_json::to_value(rows)?;
        crate::metrics::time_db("upsert_worker_rows", async move {
            sqlx::query(UPSERT_WORKERS)
                .bind(machine)
                .bind(&payload)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn finish_worker(
        &self,
        machine: Uuid,
        finish: &WorkerFinish,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("finish_worker", async move {
            let first: bool = sqlx::query_scalar(FINISH_WORKER)
                .bind(machine)
                .bind(&finish.worker)
                .bind(&finish.role)
                .bind(finish.boot_id)
                .bind(&finish.cadence_kind)
                .bind(finish.cadence_secs)
                .bind(finish.record_interval_secs)
                .bind(finish.lease_timeout_secs)
                .bind(finish.finished_at)
                .bind(&finish.outcome)
                .bind(&finish.due)
                .bind(finish.window_start)
                .bind(&finish.trigger)
                .bind(&finish.error)
                .bind(finish.before_finished)
                .bind(finish.before_window)
                .bind(finish.seeded)
                .bind(finish.started_at)
                .bind(&finish.result)
                .bind(finish.useful_at)
                .bind(sqlx::types::Json(&finish.failing))
                .fetch_one(&self.pool)
                .await?;
            Ok(first)
        })
        .await
    }

    pub async fn add_worker_hours(
        &self,
        machine: Uuid,
        rows: &[WorkerHourCounts],
    ) -> Result<(), PersistError> {
        if rows.is_empty() {
            return Ok(());
        }
        let workers: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        let hours: Vec<DateTime<Utc>> = rows.iter().map(|r| r.1).collect();
        let runs: Vec<i32> = rows.iter().map(|r| r.2).collect();
        let empty_runs: Vec<i32> = rows.iter().map(|r| r.3).collect();
        let skips: Vec<i32> = rows.iter().map(|r| r.4).collect();
        let failures: Vec<i32> = rows.iter().map(|r| r.5).collect();
        crate::metrics::time_db("add_worker_hours", async move {
            sqlx::query(ADD_WORKER_HOURS)
                .bind(machine)
                .bind(&workers)
                .bind(&hours)
                .bind(&runs)
                .bind(&empty_runs)
                .bind(&skips)
                .bind(&failures)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn prune_worker_history(
        &self,
        machine: Uuid,
        older_than: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("prune_worker_history", async move {
            let deleted: i64 = sqlx::query_scalar(PRUNE_WORKER_HISTORY)
                .bind(machine)
                .bind(older_than)
                .fetch_one(&self.pool)
                .await?;
            Ok(u64::try_from(deleted).unwrap_or(0))
        })
        .await
    }
}
