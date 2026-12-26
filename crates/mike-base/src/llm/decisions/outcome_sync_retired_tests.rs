use chrono::{Duration, Utc};
use serde_json::json;

use super::outcome_sync_support_tests::{Env, NewRecord, pair};

async fn label(env: &Env, record: i64, label: &str, source: &str) -> anyhow::Result<()> {
    super::store(&env.handle)
        .insert_decision_outcome(record, label, source, &json!({}))
        .await?;
    Ok(())
}

async fn retired(env: &Env) -> anyhow::Result<Vec<(String, String)>> {
    Ok(
        sqlx::query_as("SELECT point, label_source FROM decisions.retired_labels")
            .fetch_all(env.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn retired_sources_stay_on_record_but_are_not_read() -> anyhow::Result<()> {
    let Some(env) = Env::boot(0).await? else {
        return Ok(());
    };
    let since = Utc::now() - Duration::days(1);
    let gone = retired(&env).await?;
    for source in ["operator_label", "operator_gold_axes"] {
        assert!(gone.contains(&pair("turn_judge", source)));
    }
    let mut retired_only = Vec::new();
    for (point, source) in &gone {
        let record = env.record(NewRecord::new(point, "sent")).await?;
        label(&env, record, "right", source).await?;
        retired_only.push(record);
    }
    let both = env.record(NewRecord::new("turn_judge", "sent")).await?;
    label(&env, both, "right", "operator_label").await?;
    label(&env, both, "wrong", "second_answer").await?;
    let store = super::store(&env.handle);
    let labelled = store.labelled_decisions(since).await?;
    let counts = store.decision_point_counts(since).await?;
    assert_eq!(labelled.len(), 1);
    assert_eq!(labelled[0].point, "turn_judge");
    assert!(!labelled[0].is_right);
    let judge = counts
        .iter()
        .find(|c| c.point == "turn_judge")
        .map(|c| c.labelled);
    assert_eq!(judge, Some(1));
    for record in retired_only {
        assert_eq!(env.labels(record).await?.len(), 1);
    }
    env.finish().await
}
