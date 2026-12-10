use chrono::{Duration, Utc};

use super::fixture::Fixture;
use super::unresolved::BreakdownRow;

#[tokio::test]
async fn project_unresolved_breakdown_function_matches_breakdown() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("app").await?;
    let location = fx.location(project, &fx.root("app")).await?;
    fx.unresolved("/opt/elsewhere").await?;
    fx.unresolved("/tmp/claude-1000/x/scratchpad").await?;
    fx.unresolved(&format!("{}/src", fx.root("app"))).await?;
    fx.located(&fx.root("app"), project, location, "location")
        .await?;
    fx.located("/opt/not-the-checkout", project, location, "location")
        .await?;
    let until = Utc::now() + Duration::minutes(1);
    let since = until - Duration::hours(1);

    let rows: Vec<BreakdownRow> = sqlx::query_as(
        "SELECT bucket, reason, sessions FROM projects.unresolved_breakdown($1, $2, $3)
          ORDER BY bucket, reason",
    )
    .bind(fx.machine)
    .bind(since)
    .bind(until)
    .fetch_all(fx.handle.pool())
    .await?;
    let got: Vec<(&str, &str, i64)> = rows
        .iter()
        .map(|r| (r.bucket.as_str(), r.reason.as_str(), r.sessions))
        .collect();
    assert_eq!(
        got,
        vec![
            ("located", "misplaced", 1),
            ("located", "placed", 1),
            ("unresolved", "other", 1),
            ("unresolved", "transient_folder", 1),
            ("unresolved", "under_known_location", 1),
        ]
    );
    let breakdown = fx
        .handle
        .session_breakdown(Some(fx.machine), since, until)
        .await?;
    assert_eq!(breakdown, rows);
    let elsewhere = fx
        .handle
        .session_breakdown(Some(fx.other_machine), since, until)
        .await?;
    assert!(elsewhere.is_empty());
    fx.db.cleanup().await
}
