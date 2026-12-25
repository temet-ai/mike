use anyhow::Context as _;
use axum::Json;
use axum::extract::{Query, State};
use chrono::{DateTime, Utc};

use super::consolidation::{
    ConsolidationRunDto, ConsolidationRunsListParams, list_consolidation_runs,
};
use crate::config::ProxyConfig;
use crate::lesson_worker::gc::run_gc;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
    state: AppState,
}

impl World {
    async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .context("MIKE_TEST_ADMIN_URL required")?;
        let persist = db.persist().await?;
        let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        state.persist = Some(persist.clone());
        Ok(Self { db, persist, state })
    }

    async fn runs(&self, kind: &str) -> anyhow::Result<Vec<ConsolidationRunDto>> {
        let params = ConsolidationRunsListParams {
            kind: Some(kind.to_owned()),
            ..ConsolidationRunsListParams::default()
        };
        let Ok(Json(answer)) =
            list_consolidation_runs(State(self.state.clone()), Query(params)).await
        else {
            anyhow::bail!("the runs route refused the kind {kind}");
        };
        Ok(answer.page.items)
    }

    async fn left_running(&self, kind: &str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO memory.consolidation_runs (run_kind_id, trigger_id, status_id, started_at)
             SELECT k.id, t.id, s.id, now() - interval '35 days'
               FROM memory.consolidation_run_kinds k, memory.consolidation_triggers t,
                    memory.consolidation_run_statuses s
              WHERE k.code = $1 AND t.code = 'schedule' AND s.code = 'running'
             RETURNING id",
        )
        .bind(kind)
        .fetch_one(self.persist.pool())
        .await?)
    }

    async fn expired_lesson(&self) -> anyhow::Result<()> {
        let project = seed_project(self.persist.pool(), "gc-runs").await?;
        sqlx::query(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, source_id, expires_at)
             SELECT $1, k.id, 'stale', s.id, o.id, now() - interval '1 hour'
               FROM memory.lesson_kinds k, memory.lesson_stages s, memory.lesson_sources o
              WHERE k.code = 'warning' AND s.code = 'daily' AND o.code = 'operator'",
        )
        .bind(project)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    async fn clock(&self) -> anyhow::Result<DateTime<Utc>> {
        Ok(sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(self.persist.pool())
            .await?)
    }

    async fn finish(self) -> anyhow::Result<()> {
        self.persist.pool().close().await;
        self.db.cleanup().await
    }
}

fn started(run: &ConsolidationRunDto) -> anyhow::Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(&run.started_at)?.to_utc())
}

#[tokio::test]
async fn passes_with_nothing_to_remove_give_the_time_of_the_latest_in_one_row() -> anyhow::Result<()>
{
    let world = World::new().await?;
    for pass in 1..=2 {
        let before = world.clock().await?;
        assert!(run_gc(&world.persist).await?);

        let runs = world.runs("gc").await?;
        let [run] = runs.as_slice() else {
            anyhow::bail!("pass {pass}: one run expected, the route gave {runs:?}");
        };
        assert_eq!(run.status, "completed");
        assert_eq!(run.action_count, 0);
        assert!(
            started(run)? >= before,
            "pass {pass}: {} is before the pass began at {before}",
            run.started_at
        );
    }
    world.finish().await
}

#[tokio::test]
async fn runs_left_running_by_a_stopped_mike_are_given_as_failed_with_the_reason()
-> anyhow::Result<()> {
    let world = World::new().await?;
    let gc = world.left_running("gc").await?;
    let session = world.left_running("session").await?;
    let tonight = world.clock().await?;
    let upkeep = world
        .persist
        .lessons()
        .open_upkeep_run(tonight, "schedule")
        .await?;

    assert!(run_gc(&world.persist).await?);

    for (kind, id) in [("gc", gc), ("session", session)] {
        let runs = world.runs(kind).await?;
        assert!(runs.iter().all(|run| run.status != "running"), "{runs:?}");
        let run = runs
            .iter()
            .find(|run| run.id == id)
            .with_context(|| format!("the {kind} run is gone"))?;
        assert_eq!(run.status, "failed");
        assert_eq!(
            run.error.as_deref(),
            Some("mike stopped before it finished")
        );
        assert!(run.finished_at.is_some());
    }
    let newest = world.runs("gc").await?;
    assert_eq!(
        newest.first().map(|run| run.status.as_str()),
        Some("completed")
    );
    let upkeep_runs = world.runs("upkeep").await?;
    assert!(
        upkeep_runs
            .iter()
            .any(|run| run.id == upkeep.id && run.status == "running"),
        "tonight's upkeep is resumed by the next machine: {upkeep_runs:?}"
    );
    world.finish().await
}

#[tokio::test]
async fn a_pass_that_removed_a_lesson_is_kept_beside_later_empty_passes() -> anyhow::Result<()> {
    let world = World::new().await?;
    world.expired_lesson().await?;

    for _ in 0..3 {
        assert!(run_gc(&world.persist).await?);
    }

    let actions: Vec<i64> = world
        .runs("gc")
        .await?
        .iter()
        .map(|run| run.action_count)
        .collect();
    assert_eq!(actions, [0, 1]);
    world.finish().await
}
