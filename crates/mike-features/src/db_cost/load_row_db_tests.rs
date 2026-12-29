use chrono::{DateTime, Duration};

use super::*;
use crate::config::db_cost::DbCostConfig;
use crate::db_cost::report::{build, read_failed, warming_up};
use crate::db_cost::snapshot::{Counters, Window};
use crate::store::persistence::test_support::{TestDb, seed_machine};

fn report_of(db_secs: f64) -> DbCostReport {
    let to = Utc::now();
    let window = Window {
        from: to - Duration::hours(1),
        to,
        stats_reset: None,
        deltas: vec![(
            7,
            Counters {
                calls: 10,
                exec_ms: db_secs * 1000.0,
                ..Counters::default()
            },
        )],
    };
    build(&window, None, &DbCostConfig::default(), to)
}

type Stored = (String, f64, DateTime<Utc>);

async fn stored(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<Option<Stored>> {
    Ok(sqlx::query_as(
        "SELECT condition, (detail->>'db_secs_per_hour')::float8, since
           FROM state.dependencies WHERE machine_uuid = $1 AND dependency = $2",
    )
    .bind(machine)
    .bind(DEPENDENCY)
    .fetch_optional(persist.pool())
    .await?)
}

async fn after(
    persist: &PersistHandle,
    machine: Uuid,
    report: &DbCostReport,
) -> anyhow::Result<Stored> {
    write(persist, machine, report).await?;
    stored(persist, machine)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no database_load row"))
}

#[tokio::test]
async fn stored_load_figures_follow_each_report_of_the_same_condition() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = factory.acquire().await?.persist().await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let config = DbCostConfig::default();

    write(&persist, machine, &warming_up(Utc::now(), &config)).await?;
    assert_eq!(stored(&persist, machine).await?, None);

    let (condition, figure, since) = after(&persist, machine, &report_of(2625.0)).await?;
    assert_eq!((condition.as_str(), figure), ("high", 2625.0));
    let (condition, figure, still) = after(&persist, machine, &report_of(1000.0)).await?;
    assert_eq!((condition.as_str(), figure), ("high", 1000.0));
    assert_eq!(still, since);

    let failed = read_failed(Utc::now(), &config, &"no answer");
    let unchanged = after(&persist, machine, &failed).await?;
    assert_eq!(unchanged, ("high".to_owned(), 1000.0, since));

    let slow_statement = report_of(537.0);
    assert!(!slow_statement.offenders.is_empty());
    let (condition, figure, moved) = after(&persist, machine, &slow_statement).await?;
    assert_eq!((condition.as_str(), figure), ("ok", 537.0));
    assert!(moved > since);
    Ok(())
}
