use super::outcome_sync_support_tests::Env;
use crate::settings::meta_decisions::{FLEET_POINTS, POINTS};

const DOC: &str = include_str!("../../../../../docs/DECISION_LABELS.md");

#[test]
fn every_decision_point_has_a_row_in_the_label_table() {
    let points = POINTS
        .iter()
        .map(|p| p.point)
        .chain(FLEET_POINTS.iter().map(|p| p.point));
    let missing: Vec<&str> = points
        .filter(|point| !DOC.contains(&format!("\n| `{point}` | ")))
        .collect();
    assert!(
        missing.is_empty(),
        "no row in docs/DECISION_LABELS.md: {missing:?}"
    );
}

#[tokio::test]
async fn every_source_and_writer_in_the_table_is_the_databases() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let known: Vec<(String, String)> =
        sqlx::query_as("SELECT label_source, writer FROM decisions.label_writers")
            .fetch_all(env.handle.pool())
            .await?;
    let rows: Vec<Vec<&str>> = DOC
        .lines()
        .filter(|line| line.starts_with('|') && line.matches(" | ").count() == 5)
        .map(|line| line.trim_matches('|').split(" | ").map(str::trim).collect())
        .collect();
    let mut checked = 0;
    for row in &rows {
        let Some(source) = row[1].strip_prefix('`').and_then(|s| s.strip_suffix('`')) else {
            continue;
        };
        let writer = known
            .iter()
            .find(|(name, _)| name == source)
            .map(|(_, writer)| writer.as_str());
        let expected = match row[3] {
            "the supply verdicts" => "mixed",
            stated => stated,
        };
        assert_eq!(writer, Some(expected), "{source}");
        checked += 1;
    }
    assert!(checked > 40, "{checked}");
    env.finish().await
}
