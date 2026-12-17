use chrono::{DateTime, Utc};
use mike::store::persistence::test_support::seed_machine;
use sqlx::PgPool;
use uuid::Uuid;

use crate::test_db::TestDb;

const WINDOW: &str = include_str!("../../../../../docs/measurements/project-work-window.sql");

struct Boot {
    machine: Uuid,
    started_hours_ago: f64,
    ended_hours_ago: Option<f64>,
    has_change: bool,
}

fn boot(machine: Uuid, started: f64, ended: Option<f64>, has_change: bool) -> Boot {
    Boot {
        machine,
        started_hours_ago: started,
        ended_hours_ago: ended,
        has_change,
    }
}

async fn hours_of_window(pool: &PgPool, boots: &[Boot]) -> anyhow::Result<Option<(f64, f64, i64)>> {
    sqlx::query("DELETE FROM state.boots").execute(pool).await?;
    let machines: Vec<Uuid> = boots.iter().map(|boot| boot.machine).collect();
    let started: Vec<f64> = boots.iter().map(|boot| boot.started_hours_ago).collect();
    let ended: Vec<Option<f64>> = boots.iter().map(|boot| boot.ended_hours_ago).collect();
    let changed: Vec<bool> = boots.iter().map(|boot| boot.has_change).collect();
    sqlx::query(
        "INSERT INTO state.boots
             (machine_uuid, boot_generation, db_tier, started_at, stopped_at, heartbeat_at, known_roles)
         SELECT machine, gen_random_uuid(), 'shared', now() - interval '1 hour' * started,
                now() - interval '1 hour' * ended, now() - interval '1 hour' * coalesce(ended, 0),
                CASE WHEN changed THEN ARRAY['judge_worker', 'lesson_upkeep']
                     ELSE ARRAY['judge_worker'] END
           FROM unnest($1::uuid[], $2::float8[], $3::float8[], $4::bool[])
                AS b(machine, started, ended, changed)",
    )
    .bind(machines)
    .bind(started)
    .bind(ended)
    .bind(changed)
    .execute(pool)
    .await?;
    let found: Option<(DateTime<Utc>, DateTime<Utc>, i64)> =
        sqlx::query_as(WINDOW).fetch_optional(pool).await?;
    let ago = |at: DateTime<Utc>| ((Utc::now() - at).as_seconds_f64() / 3_600.0).round();
    Ok(found.map(|(lo, hi, machines)| (ago(lo), ago(hi), machines)))
}

#[tokio::test]
async fn measurement_window_needs_a_full_day_on_every_machine() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let pool = handle.pool();
    let one = seed_machine(pool, Uuid::new_v4()).await?;
    let two = seed_machine(pool, Uuid::new_v4()).await?;
    let installed = sqlx::query(
        "UPDATE _sqlx_migrations SET installed_on = now() - interval '80 hours'
          WHERE description = 'project work'",
    )
    .execute(pool)
    .await?;
    assert_eq!(installed.rows_affected(), 1);
    let upgraded = || {
        vec![
            boot(one, 90.0, Some(50.0), false),
            boot(one, 49.95, None, true),
            boot(two, 90.0, Some(30.0), false),
        ]
    };

    let mut boots = upgraded();
    boots.push(boot(two, 29.9, None, true));
    assert_eq!(
        hours_of_window(pool, &boots).await?,
        Some((30.0, 6.0, 2)),
        "the day starts when the last machine runs the change"
    );

    let mut restarted = upgraded();
    restarted.push(boot(two, 29.9, Some(5.0), true));
    restarted.push(boot(two, 4.9, None, true));
    assert_eq!(
        hours_of_window(pool, &restarted).await?,
        Some((30.0, 6.0, 2)),
        "a restart onto another build with the change keeps the window"
    );

    let mut too_recent = upgraded();
    too_recent.push(boot(two, 24.5, None, true));
    assert_eq!(hours_of_window(pool, &too_recent).await?, None);

    let mut rolled_back = upgraded();
    rolled_back.push(boot(two, 29.9, Some(3.0), true));
    rolled_back.push(boot(two, 2.9, Some(1.0), false));
    assert_eq!(
        hours_of_window(pool, &rolled_back).await?,
        None,
        "a machine on the older build is not covered"
    );
    rolled_back.push(boot(two, 0.9, None, true));
    assert_eq!(
        hours_of_window(pool, &rolled_back).await?,
        None,
        "the boot before the rollback must not count for the upgrade after it"
    );

    let mut long_gap = upgraded();
    long_gap.push(boot(two, 29.9, Some(10.0), true));
    long_gap.push(boot(two, 9.0, None, true));
    assert_eq!(hours_of_window(pool, &long_gap).await?, None);

    let mut down = upgraded();
    down.push(boot(two, 29.9, Some(0.5), true));
    assert_eq!(hours_of_window(pool, &down).await?, None);
    db.cleanup().await
}
