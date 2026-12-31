use sqlx::types::Json;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use super::JobRunRow;
use crate::mike_state::failing::Failing;
use crate::scheduled_jobs::reasons::{Ended, how_it_ended};
use crate::scheduled_jobs::report::RunReportFile;
use crate::store::persistence::PersistError;
use crate::store::persistence::web_repo::WebDb;

type Tx = Transaction<'static, Postgres>;

struct LatestRun {
    id: i64,
    failing: Option<Failing>,
}

fn after(before: &Failing, run: &JobRunRow) -> Failing {
    match how_it_ended(run) {
        Ended::Well => Failing::default(),
        Ended::Failed(reasons) => Failing::after(before, &reasons, run.started_at),
        Ended::NotCounted => before.clone(),
    }
}

async fn lock_job(tx: &mut Tx, job: &str, scope: Option<Uuid>) -> Result<(), PersistError> {
    let key = format!(
        "jobs.runs:{job}:{}",
        scope.map_or_else(String::new, |machine| machine.to_string())
    );
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(key)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn latest_run(
    tx: &mut Tx,
    job: &str,
    scope: Option<Uuid>,
) -> Result<Option<LatestRun>, PersistError> {
    let row = sqlx::query!(
        r#"SELECT id, failing AS "failing: Json<Failing>"
             FROM jobs.runs
            WHERE job_name = $1
              AND ($2::uuid IS NULL OR machine_uuid = $2)
            ORDER BY started_at DESC
            LIMIT 1"#,
        job,
        scope,
    )
    .fetch_optional(&mut **tx)
    .await?;
    Ok(row.map(|row| LatestRun {
        id: row.id,
        failing: row.failing.map(|failing| failing.0),
    }))
}

async fn replayed(tx: &mut Tx, job: &str, scope: Option<Uuid>) -> Result<Failing, PersistError> {
    let runs = sqlx::query_as!(
        JobRunRow,
        r#"SELECT job_name, machine_uuid, trigger, started_at, finished_at, duration_ms,
                  result_kind, exit_code, result_detail, output_tail,
                  consecutive_failures, retry_after
             FROM jobs.runs
            WHERE job_name = $1
              AND ($2::uuid IS NULL OR machine_uuid = $2)
              AND started_at > COALESCE(
                    (SELECT max(good.started_at)
                       FROM jobs.runs good
                      WHERE good.job_name = $1
                        AND ($2::uuid IS NULL OR good.machine_uuid = $2)
                        AND good.result_kind = 'succeeded'),
                    '-infinity'::timestamptz)
            ORDER BY started_at"#,
        job,
        scope,
    )
    .fetch_all(&mut **tx)
    .await?;
    Ok(runs
        .iter()
        .fold(Failing::default(), |before, run| after(&before, run)))
}

async fn failing_before(
    tx: &mut Tx,
    job: &str,
    scope: Option<Uuid>,
) -> Result<Failing, PersistError> {
    match latest_run(tx, job, scope).await? {
        None => Ok(Failing::default()),
        Some(LatestRun {
            failing: Some(failing),
            ..
        }) => Ok(failing),
        Some(_) => replayed(tx, job, scope).await,
    }
}

async fn insert_run(tx: &mut Tx, run: &JobRunRow, failing: &Failing) -> Result<i64, PersistError> {
    let id = sqlx::query_scalar!(
        r#"INSERT INTO jobs.runs
               (job_name, machine_uuid, trigger, started_at, finished_at, duration_ms,
                result_kind, exit_code, result_detail, output_tail,
                consecutive_failures, retry_after, failing)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
           RETURNING id"#,
        run.job_name,
        run.machine_uuid,
        run.trigger,
        run.started_at,
        run.finished_at,
        run.duration_ms,
        run.result_kind,
        run.exit_code,
        run.result_detail,
        run.output_tail,
        run.consecutive_failures,
        run.retry_after,
        Json(failing) as _,
    )
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

async fn insert_report(tx: &mut Tx, run: i64, report: &RunReportFile) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO jobs.run_reports (run_id, path, body) VALUES ($1, $2, $3)",
        run,
        report.path,
        report.body,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl WebDb<'_> {
    pub(crate) async fn record_scheduled_job_run(
        self,
        run: &JobRunRow,
        scope: Option<Uuid>,
        report: Option<&RunReportFile>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("record_scheduled_job_run", async move {
            let mut tx = self.pool.begin().await?;
            lock_job(&mut tx, &run.job_name, scope).await?;
            let before = failing_before(&mut tx, &run.job_name, scope).await?;
            let id = insert_run(&mut tx, run, &after(&before, run)).await?;
            if let Some(report) = report {
                insert_report(&mut tx, id, report).await?;
            }
            tx.commit().await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn count_earlier_job_failures(
        self,
        job: &str,
        scope: Option<Uuid>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("count_earlier_job_failures", async move {
            let mut tx = self.pool.begin().await?;
            lock_job(&mut tx, job, scope).await?;
            if let Some(LatestRun { id, failing: None }) = latest_run(&mut tx, job, scope).await? {
                let failing = replayed(&mut tx, job, scope).await?;
                sqlx::query!(
                    "UPDATE jobs.runs SET failing = $2 WHERE id = $1",
                    id,
                    Json(&failing) as _,
                )
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok(())
        })
        .await
    }

    pub(crate) async fn scheduled_job_run_report(
        self,
        run: i64,
    ) -> Result<Option<String>, PersistError> {
        crate::metrics::time_db("scheduled_job_run_report", async move {
            let body =
                sqlx::query_scalar!("SELECT body FROM jobs.run_reports WHERE run_id = $1", run)
                    .fetch_optional(&self.pool)
                    .await?;
            Ok(body)
        })
        .await
    }
}
