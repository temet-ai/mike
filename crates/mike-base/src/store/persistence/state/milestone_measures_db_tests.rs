use std::collections::BTreeMap;

use chrono::{DateTime, Duration, TimeZone, Utc};
use uuid::Uuid;

use super::db_test_support::{isolated, machine};
use super::milestone_measures::MilestoneMeasure;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;

fn window_start() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2001, 1, 1, 0, 0, 0).unwrap()
}

fn at(hour: i64, minute: i64) -> DateTime<Utc> {
    window_start() + Duration::hours(hour) + Duration::minutes(minute)
}

async fn measures(
    handle: &PersistHandle,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> anyhow::Result<BTreeMap<String, MilestoneMeasure>> {
    Ok(handle
        .milestone_measures(from, to)
        .await?
        .into_iter()
        .map(|m| (m.measure.clone(), m))
        .collect())
}

fn value(got: &BTreeMap<String, MilestoneMeasure>, name: &str) -> f64 {
    got.get(name)
        .unwrap_or_else(|| panic!("{name} missing from {got:?}"))
        .value
}

async fn block(
    handle: &PersistHandle,
    session: Uuid,
    request: i64,
    repeat_of: Option<i64>,
    seen_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO requests.injected_blocks
             (session_uuid, request_id, root_request_id, source, content_sha256, carrier,
              repeat_of_request_id, seen_at)
         VALUES ($1, $2, 1, 'lesson', 'x', 'proxy', $3, $4)",
    )
    .bind(session)
    .bind(request)
    .bind(repeat_of)
    .bind(seen_at)
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn milestone_measures_counts_repeated_blocks() -> anyhow::Result<()> {
    let (db, handle) = isolated().await?;
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    block(&handle, first, 1, None, at(1, 0)).await?;
    block(&handle, first, 2, Some(1), at(2, 0)).await?;
    block(&handle, first, 3, Some(1), at(3, 0)).await?;
    block(&handle, second, 4, Some(1), at(4, 0)).await?;
    block(&handle, second, 5, Some(1), at(30, 0)).await?;
    let got = measures(&handle, at(0, 0), at(24, 0)).await?;
    assert_eq!(value(&got, "repeated_blocks"), 3.0);
    assert_eq!(value(&got, "repeated_block_sessions"), 2.0);
    db.cleanup().await
}

#[tokio::test]
async fn milestone_measures_passes_actor_figures() -> anyhow::Result<()> {
    let (db, handle) = isolated().await?;
    let sentinel = handle.sentinel_project_id().await?;
    let session_id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind,
                                        kind_rule)
         VALUES (gen_random_uuid(), $1, $2, $2, 'interactive', 'launch_plain')
         RETURNING id",
    )
    .bind(sentinel)
    .bind(at(0, 0))
    .fetch_one(handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, created_at)
         SELECT 'session_judge', 'test/model', 'ok', $1, NULL, $2 + make_interval(mins => n)
           FROM generate_series(1, 2) n",
    )
    .bind(session_id)
    .bind(at(5, 0))
    .execute(handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, created_at)
         VALUES ('steerer', 'test/model', 'ok', NULL, 'fleet_steerer', $1)",
    )
    .bind(at(6, 0))
    .execute(handle.pool())
    .await?;
    let got = measures(&handle, at(0, 0), at(24, 0)).await?;
    assert_eq!(value(&got, "session_calls_without_session"), 1.0);
    assert_eq!(value(&got, "max_calls_one_session_24h"), 2.0);
    for name in [
        "calls_on_unattended_kinds",
        "calls_after_quiet_day",
        "turns_judged_twice",
        "lesson_questions_repeated_in_context",
    ] {
        assert_eq!(value(&got, name), 0.0, "{name}");
    }
    assert!(!got.contains_key("daily_call_cap"));
    db.cleanup().await
}

#[tokio::test]
async fn milestone_measures_counts_unresolved_and_misplaced() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("app").await?;
    let location = fx.location(project, &fx.root("app")).await?;
    fx.unresolved("/opt/elsewhere-a").await?;
    fx.unresolved("/opt/elsewhere-b").await?;
    fx.unresolved("/tmp/claude-1000/x/scratchpad").await?;
    fx.located("/opt/not-the-checkout", project, location, "location")
        .await?;
    let until = Utc::now() + Duration::minutes(1);
    let got = measures(&fx.handle, until - Duration::hours(1), until).await?;
    assert_eq!(value(&got, "unresolved_sessions"), 3.0);
    assert_eq!(value(&got, "misplaced_sessions"), 1.0);
    let detail = &got["unresolved_sessions"].detail;
    assert_eq!(detail["other"], 2);
    assert_eq!(detail["transient_folder"], 1);
    fx.db.cleanup().await
}

async fn boot(
    handle: &PersistHandle,
    machine: Uuid,
    started_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at)
         VALUES ($1, gen_random_uuid(), 'shared', $2)",
    )
    .bind(machine)
    .bind(started_at)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn call(
    handle: &PersistHandle,
    machine: Uuid,
    role: &str,
    steerer: Option<i64>,
    turn: i64,
    created_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, machine_uuid, steerer_id, operator_turn_id,
                                created_at)
         VALUES ($1, 'test/model', 'ok', $2, $3, $4, $5)",
    )
    .bind(role)
    .bind(machine)
    .bind(steerer)
    .bind(turn)
    .bind(created_at)
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn milestone_measures_splits_restart_repeats() -> anyhow::Result<()> {
    let (db, handle) = isolated().await?;
    let machine = machine(&handle).await?;
    boot(&handle, machine, at(10, 0)).await?;
    call(&handle, machine, "steerer", Some(1), 1, at(10, 5)).await?;
    call(&handle, machine, "steerer", Some(1), 1, at(10, 10)).await?;
    call(&handle, machine, "steerer", Some(1), 1, at(12, 0)).await?;
    call(&handle, machine, "judge_worker", None, 7, at(10, 1)).await?;
    call(&handle, machine, "judge_worker", None, 7, at(10, 2)).await?;
    call(&handle, machine, "judge_worker", None, 7, at(13, 0)).await?;
    call(&handle, machine, "judge_worker", None, 7, at(14, 0)).await?;
    let got = measures(&handle, at(0, 0), at(24, 0)).await?;
    assert_eq!(value(&got, "steerer_repeats_after_restart"), 1.0);
    assert_eq!(value(&got, "steerer_repeats_other_times"), 1.0);
    let after = value(&got, "turn_judge_repeats_per_hour_after_restart");
    let other = value(&got, "turn_judge_repeats_per_hour_other_times");
    assert!((after - 2.0).abs() < 1e-6, "{after}");
    assert!((other - 2.0 / 23.5).abs() < 1e-6, "{other}");
    let detail = &got["steerer_repeats_after_restart"].detail[machine.to_string()];
    assert_eq!(detail["repeats"], 1);
    db.cleanup().await
}
