use chrono::{DateTime, TimeZone, Utc};
use uuid::Uuid;

use crate::api::cross_crate_tests::rerank_nightly_worker_tests::{
    seed_events, seeded_documents, tuning_on,
};
use crate::api::rerank_search::harness::Harness;
use crate::rerank_nightly::{PAIRS, Pass, Records, Stop, Tick, WORKER, run_tick};
use crate::store::persistence::test_support::seed_machine;

const REPEATS: &str = r"
with r as (
  select r.*, w.cadence_secs, b.started_at as boot_at
  from state.worker_boot_runs r
  join state.boots b on b.id = r.boot_id
  join state.workers w on w.machine_uuid = r.machine_uuid and w.worker = r.worker
  where b.started_at >= $1 and r.machine_uuid = $2)
select
  count(*) as observed,
  count(*) filter (where last_finished_before is null) as no_prior,
  count(*) filter (where first_due in ('scheduled','catch_up')
                     and cadence_secs >= 3600
                     and first_run_at < boot_at + interval '10 minutes'
                     and first_run_at - last_finished_before < make_interval(secs => cadence_secs)) as restart_repeats,
  count(*) filter (where first_due = 'window_once'
                     and first_window_start = last_window_before) as window_repeats
from r";

type Stored = (Option<DateTime<Utc>>, Option<String>, Option<DateTime<Utc>>);

fn t(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, day, hour, minute, 0)
        .single()
        .unwrap_or_default()
}

async fn boot(harness: &Harness, machine: Uuid) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier)
         VALUES ($1, $2, 'shared') RETURNING id",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .fetch_one(harness.handle.pool())
    .await?)
}

async fn tick(harness: &Harness, records: &Records, now: DateTime<Utc>) -> Tick {
    run_tick(
        &harness.state.knowledge_state(),
        &harness.handle,
        records,
        now,
    )
    .await
}

async fn ran(harness: &Harness, records: &Records, now: DateTime<Utc>) -> anyhow::Result<Pass> {
    match tick(harness, records, now).await {
        Tick::Ran(pass) => Ok(pass),
        other => anyhow::bail!("the tick at {now} must run, got {other:?}"),
    }
}

async fn stored(harness: &Harness, machine: Uuid, worker: &str) -> anyhow::Result<Stored> {
    Ok(sqlx::query_as(
        "SELECT last_finished_at, last_due, last_window_start FROM state.workers
          WHERE machine_uuid = $1 AND worker = $2",
    )
    .bind(machine)
    .bind(worker)
    .fetch_one(harness.handle.pool())
    .await?)
}

async fn repeats(
    harness: &Harness,
    machine: Uuid,
    deploy: DateTime<Utc>,
) -> anyhow::Result<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(REPEATS)
        .bind(deploy)
        .bind(machine)
        .fetch_one(harness.handle.pool())
        .await?)
}

async fn first_boot(harness: &Harness, machine: Uuid) -> anyhow::Result<()> {
    let records = Records::open(Some(&harness.handle)).await;
    records.main.set_last_finished_for_tests(t(9, 4, 0));
    first_window_pass(harness, &records).await?;
    second_window_pass(harness, &records, machine).await
}

async fn first_window_pass(harness: &Harness, records: &Records) -> anyhow::Result<()> {
    assert_eq!(
        tick(harness, records, t(9, 21, 50)).await,
        Tick::OutsideWindow
    );

    let first = ran(harness, records, t(9, 22, 0)).await?;
    assert_eq!(first.stopped, Some(Stop::MoreToGrade));
    assert_eq!(first.graded, 200);
    assert_eq!(records.main.row().last_due.as_deref(), Some("window_pass"));
    assert_eq!(records.pairs.last_finished(), None);
    Ok(())
}

async fn second_window_pass(
    harness: &Harness,
    records: &Records,
    machine: Uuid,
) -> anyhow::Result<()> {
    let second = ran(harness, records, t(9, 22, 10)).await?;
    assert_eq!(second.stopped, None);
    assert_eq!(second.graded, 1);
    let main = stored(harness, machine, WORKER.name).await?;
    assert_eq!(main.1.as_deref(), Some("window_pass"));
    let pairs = stored(harness, machine, PAIRS.name).await?;
    assert_eq!(pairs.1.as_deref(), Some("window_once"));
    assert_eq!(pairs.2, Some(t(9, 22, 0)));
    Ok(())
}

async fn restarted(
    harness: &Harness,
    machine: Uuid,
    project: i64,
    used: &str,
) -> anyhow::Result<()> {
    crate::mike_state::set_current_boot(boot(harness, machine).await?);
    seed_events(harness, project, &[used], 1).await?;
    let pairs_before = stored(harness, machine, PAIRS.name).await?;
    let records = Records::open(Some(&harness.handle)).await;
    assert_eq!(records.pairs.last_window_start(), Some(t(9, 22, 0)));

    let third = ran(harness, &records, t(9, 23, 0)).await?;
    assert_eq!(third.graded, 1);
    assert_eq!(third.lesson_pairs, 0);
    assert_eq!(records.main.row().last_due.as_deref(), Some("window_pass"));
    assert_eq!(stored(harness, machine, PAIRS.name).await?, pairs_before);
    outside_the_next_window(harness, &records).await;
    Ok(())
}

async fn outside_the_next_window(harness: &Harness, records: &Records) {
    assert_eq!(
        tick(harness, records, t(10, 4, 10)).await,
        Tick::OutsideWindow
    );
    assert_eq!(records.main.last_skip().as_deref(), Some("quiet_window"));
    assert_eq!(records.main.row().quiet_until, Some(t(10, 22, 0)));
}

async fn seed_duplicates(harness: &Harness) -> anyhow::Result<Uuid> {
    let machine = seed_machine(harness.handle.pool(), Uuid::new_v4()).await?;
    let boot_id = boot(harness, machine).await?;
    let window = t(9, 22, 0);
    sqlx::query(
        "INSERT INTO state.workers
             (machine_uuid, worker, cadence_kind, cadence_secs, record_interval_secs)
         VALUES ($1, 'test_six_hour_worker', 'every', 21600, 21600),
                ($1, 'rerank_nightly:pairs', 'window_once', 86400, 600)",
    )
    .bind(machine)
    .execute(harness.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO state.worker_boot_runs
             (machine_uuid, worker, boot_id, first_run_at, first_due, first_window_start,
              last_finished_before, last_window_before)
         SELECT $1, 'test_six_hour_worker', $2, b.started_at + interval '2 minutes', 'scheduled',
                NULL, b.started_at + interval '2 minutes' - interval '1 hour', NULL
           FROM state.boots b WHERE b.id = $2
         UNION ALL
         SELECT $1, 'rerank_nightly:pairs', $2, b.started_at + interval '3 minutes', 'window_once',
                $3, b.started_at - interval '1 hour', $3
           FROM state.boots b WHERE b.id = $2",
    )
    .bind(machine)
    .bind(boot_id)
    .bind(window)
    .execute(harness.handle.pool())
    .await?;
    Ok(machine)
}

#[tokio::test]
async fn window_worker_continuation_is_not_a_restart_repeat() -> anyhow::Result<()> {
    let harness = Harness::boot().await?;
    harness.enable_rerank(2_000);
    harness.reranker_prefers_later_documents(None).await;
    tuning_on(&harness);
    let machine = seed_machine(harness.handle.pool(), Uuid::new_v4()).await?;
    harness.handle.set_host_machine(machine);
    let deploy: DateTime<Utc> = sqlx::query_scalar("SELECT now()")
        .fetch_one(harness.handle.pool())
        .await?;
    crate::mike_state::set_current_boot(boot(&harness, machine).await?);
    let (project, references) = seeded_documents(&harness).await?;
    let used = references
        .first()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("a document must match the query"))?;
    seed_events(&harness, project, &[&used], 201).await?;

    first_boot(&harness, machine).await?;
    restarted(&harness, machine, project, &used).await?;

    assert_eq!(repeats(&harness, machine, deploy).await?, (3, 2, 0, 0));
    let duplicated = seed_duplicates(&harness).await?;
    let (_, _, restart, window) = repeats(&harness, duplicated, deploy).await?;
    assert_eq!(restart + window, 2);
    harness.cleanup().await
}
