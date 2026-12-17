use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use sqlx::{Postgres, Transaction};

use super::support::{Machine, World};
use crate::lesson_worker::nightly::{Upkeep, upkeep_step};
use crate::lesson_worker::session_consolidation_tests::fixtures::unit_vec;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::worker_roles::LESSON_UPKEEP;

const TICK: StdDuration = StdDuration::from_secs(30);

async fn daily(world: &World, project: i64, text: &str) -> anyhow::Result<i64> {
    let lesson = world.lesson(project, text, 20).await?;
    let lessons = world.persist().lessons();
    lessons
        .seed_daily(lesson, &unit_vec(0), "test-model")
        .await?;
    sqlx::query("UPDATE memory.lessons SET embedded_at = now() - interval '2 days' WHERE id = $1")
        .bind(lesson)
        .execute(world.persist().pool())
        .await?;
    Ok(lesson)
}

async fn refuse_actions_of(world: &World, project: i64) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "CREATE TABLE public.failing (project_id bigint);
         CREATE FUNCTION public.fail_night() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF EXISTS (SELECT 1 FROM public.failing f WHERE f.project_id = NEW.project_id) THEN
                 RAISE EXCEPTION 'told to fail';
             END IF;
             RETURN NEW;
         END $$;
         CREATE TRIGGER fail_night BEFORE INSERT ON memory.consolidation_actions
             FOR EACH ROW EXECUTE FUNCTION public.fail_night();",
    )
    .execute(world.persist().pool())
    .await?;
    sqlx::query("INSERT INTO public.failing VALUES ($1)")
        .bind(project)
        .execute(world.persist().pool())
        .await?;
    Ok(())
}

async fn count_upkeep_executions(persist: &PersistHandle) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "CREATE TABLE public.executions (at timestamptz DEFAULT clock_timestamp());
         CREATE FUNCTION public.log_execution() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN INSERT INTO public.executions DEFAULT VALUES; RETURN NULL; END $$;
         CREATE TRIGGER log_execution AFTER UPDATE ON memory.lesson_shape_findings
             FOR EACH STATEMENT EXECUTE FUNCTION public.log_execution();",
    )
    .execute(persist.pool())
    .await?;
    Ok(())
}

async fn upkeep_runs(persist: &PersistHandle) -> anyhow::Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT r.id, s.code FROM memory.consolidation_runs r
           JOIN memory.consolidation_run_statuses s ON s.id = r.status_id
          WHERE r.cutoff IS NOT NULL ORDER BY r.cutoff",
    )
    .fetch_all(persist.pool())
    .await?)
}

async fn executions(persist: &PersistHandle) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM public.executions")
        .fetch_one(persist.pool())
        .await?)
}

async fn hold_finding(
    persist: &PersistHandle,
    lesson: i64,
) -> anyhow::Result<Transaction<'static, Postgres>> {
    let mut tx = persist.pool().begin().await?;
    sqlx::query("SELECT 1 FROM memory.lesson_shape_findings WHERE lesson_id = $1 FOR UPDATE")
        .bind(lesson)
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

async fn wait_until_blocked(persist: &PersistHandle) -> anyhow::Result<()> {
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                  WHERE datname = current_database() AND wait_event_type = 'Lock'
                    AND query LIKE '%lesson_shape_findings%')",
            )
            .fetch_one(persist.pool())
            .await?;
            if waiting {
                return anyhow::Ok(());
            }
            tokio::time::sleep(StdDuration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(StdDuration::from_secs(4), blocked).await?
}

async fn move_lease(from: &Machine, to: &Machine) -> anyhow::Result<()> {
    assert!(from.persist.holds_worker_role(&LESSON_UPKEEP, TICK).await);
    sqlx::query(
        "UPDATE llm.worker_leases SET heartbeat_at = now() - interval '1 hour' WHERE role = $1",
    )
    .bind(LESSON_UPKEEP.name)
    .execute(from.persist.pool())
    .await?;
    assert!(to.persist.holds_worker_role(&LESSON_UPKEEP, TICK).await);
    Ok(())
}

fn in_background(
    persist: &PersistHandle,
    cutoff: DateTime<Utc>,
) -> tokio::task::JoinHandle<anyhow::Result<Upkeep>> {
    let persist = persist.clone();
    tokio::spawn(async move { Ok(upkeep_step(&persist, cutoff, "schedule").await?) })
}

#[tokio::test]
async fn failing_project_is_tried_again_without_holding_back_another() -> anyhow::Result<()> {
    let world = World::new(2, 50).await?;
    let failing = world.project("/src/failing-night").await?;
    let healthy = world.project("/src/healthy-night").await?;
    let kept_back = daily(&world, failing, "its night fails").await?;
    let moved = daily(&world, healthy, "its night works").await?;
    refuse_actions_of(&world, failing).await?;

    let outcomes = world.machines[0].round().await?;
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert_eq!(world.stage(moved).await?, "long_term");
    assert_eq!(world.stage(kept_back).await?, "daily");
    let work = world.work_for(failing, "daily_to_long_term").await?;
    assert_eq!((work.attempts, work.held), (1, false));
    assert!(
        work.last_error
            .is_some_and(|error| error.contains("told to fail"))
    );

    sqlx::query("TRUNCATE public.failing")
        .execute(world.persist().pool())
        .await?;
    assert!(world.machines[1].round().await?.is_empty(), "not due yet");
    world.pass_time(Duration::minutes(1)).await?;
    assert_eq!(world.machines[1].round().await?, [Ok(true)]);
    assert_eq!(world.stage(kept_back).await?, "long_term");
    let runs: Vec<i64> = sqlx::query_scalar(
        "SELECT count(a.id) FROM memory.consolidation_runs r
           LEFT JOIN memory.consolidation_actions a ON a.run_id = r.id GROUP BY r.id",
    )
    .fetch_all(world.persist().pool())
    .await?;
    assert_eq!(runs, [1, 1], "one run with its action for each project");
    world.finish().await
}

#[tokio::test]
async fn upkeep_has_one_run_and_one_execution_per_cutoff() -> anyhow::Result<()> {
    let world = World::new(2, 50).await?;
    let [first, second] = &world.machines[..] else {
        anyhow::bail!("two machines");
    };
    let project = world.project("/src/upkeep").await?;
    let lesson = world.lesson(project, "held for a rewrite", 20).await?;
    sqlx::query(
        "INSERT INTO memory.lesson_shape_findings (lesson_id, shape, detail, chars, found_at)
         VALUES ($1, 'over_length', 'too long', 900, now() - interval '20 days')",
    )
    .bind(lesson)
    .execute(world.persist().pool())
    .await?;
    count_upkeep_executions(world.persist()).await?;
    let tonight = Utc::now() - Duration::hours(1);
    let opened = first
        .persist
        .lessons()
        .open_upkeep_run(tonight, "schedule")
        .await?;
    sqlx::query(
        "UPDATE memory.consolidation_runs SET started_at = now() - interval '16 minutes' WHERE id = $1",
    )
    .bind(opened.id)
    .execute(world.persist().pool())
    .await?;

    let finding = hold_finding(world.persist(), lesson).await?;
    let working = in_background(&first.persist, tonight);
    wait_until_blocked(&second.persist).await?;
    move_lease(first, second).await?;
    assert_eq!(
        upkeep_step(&second.persist, tonight, "schedule").await?,
        Upkeep::HeldElsewhere
    );
    finding.rollback().await?;
    assert_eq!(working.await??, Upkeep::Finished);
    assert_eq!(
        upkeep_step(&second.persist, tonight, "schedule").await?,
        Upkeep::AlreadyRan
    );
    assert_eq!(
        upkeep_runs(world.persist()).await?,
        [(opened.id, "completed".to_owned())]
    );
    assert_eq!(executions(world.persist()).await?, 1);

    sqlx::query("UPDATE memory.lesson_shape_findings SET resolution = NULL, resolved_at = NULL")
        .execute(world.persist().pool())
        .await?;
    let before = executions(world.persist()).await?;
    let next_night = tonight + Duration::days(1);
    let finding = hold_finding(world.persist(), lesson).await?;
    let dying = in_background(&first.persist, next_night);
    wait_until_blocked(&second.persist).await?;
    dying.abort();
    assert!(dying.await.is_err_and(|error| error.is_cancelled()));
    finding.rollback().await?;
    let left_open = upkeep_runs(world.persist()).await?;
    assert_eq!(left_open.len(), 2);
    let resumed = async {
        while upkeep_step(&second.persist, next_night, "schedule").await? != Upkeep::Finished {
            tokio::time::sleep(StdDuration::from_millis(20)).await;
        }
        anyhow::Ok(())
    };
    tokio::time::timeout(StdDuration::from_secs(5), resumed).await??;
    assert_eq!(
        upkeep_runs(world.persist()).await?,
        [
            (opened.id, "completed".to_owned()),
            (left_open[1].0, "completed".to_owned())
        ]
    );
    assert_eq!(executions(world.persist()).await?, before + 1);
    world.finish().await
}
