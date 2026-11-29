use serde_json::Value;

use super::fixtures_tests::Db;

const CHECK: &str = "corrections_without_result";

async fn stored(db: &Db) -> anyhow::Result<(String, String, Value)> {
    Ok(
        sqlx::query_as("SELECT cadence, query, params FROM wright.checks WHERE name = $1")
            .bind(CHECK)
            .fetch_one(db.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn corrections_without_result_runs_on_the_daily_pass() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (cadence, _, _) = stored(&db).await?;
    assert_eq!(cadence, "daily");
    assert!(db.findings(CHECK).await?.is_empty());
    db.cleanup().await
}

#[tokio::test]
async fn corrections_without_result_evaluates_reached_lessons_once() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (_, query, params) = stored(&db).await?;
    // mike-keep: rust-sql-from-string the text is the check's own query from wright.checks, which the watch probe runs the same way (bounded.rs); the test explains that stored text, so it cannot be a literal
    let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN {query}")))
        .bind(params)
        .fetch_all(db.handle.pool())
        .await?;
    assert!(
        plan.iter().any(|line| line.trim_start() == "CTE reached"),
        "reached is not materialised:\n{}",
        plan.join("\n")
    );
    db.cleanup().await
}
