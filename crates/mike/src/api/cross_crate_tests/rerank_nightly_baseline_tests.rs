use crate::store::persistence::knowledge_repo::KnowledgePersist as _;

use serde_json::{Value, json};

use super::rerank_nightly_worker_tests::{
    at, seed_events, seeded_documents, tuning_on, with_settings_service,
};
use crate::api::rerank_search::harness::Harness;
use crate::change_log::{ChangeSource, ChangeVia};
use crate::rerank_nightly::tune::{Tuned, tune_if_due};
use crate::rerank_nightly::window_start;
use crate::store::persistence::search_grades::NewGrade;

async fn grade_turn_found_late(harness: &Harness, events: &[i64]) -> anyhow::Result<()> {
    let mut candidates: Vec<Value> = (0..6)
        .map(|i| {
            json!({"reference": format!("lesson:{i}"), "kind": "lesson",
                "lexical": 0.9 - 0.1 * f64::from(i), "semantic": 0.0, "rerank_score": null})
        })
        .collect();
    candidates.push(
        json!({"reference": "turn:t", "kind": "turn", "lexical": 0.3,
        "semantic": 0.0, "rerank_score": null}),
    );
    let candidates = Value::Array(candidates);
    let used = vec!["turn:t".to_owned()];
    for event in events {
        harness
            .handle
            .knowledge()
            .insert_search_grade(&NewGrade {
                event_id: *event,
                candidates: &candidates,
                used_references: &used,
                plain_positions: &[7],
                reranked_positions: &[7],
                first_ten: &json!([]),
                turn_prompt: None,
                relevant_references: &[],
                grader: crate::rerank_nightly::grade::GRADER,
            })
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn tune_if_due_with_the_service_on_defaults_measures_from_the_stored_ranking()
-> anyhow::Result<()> {
    let mut harness = Harness::boot().await?;
    with_settings_service(&mut harness).await?;
    harness.enable_rerank(2_000);
    tuning_on(&harness);
    let settings = harness
        .state
        .settings_service
        .clone()
        .ok_or_else(|| anyhow::anyhow!("the settings service was not set"))?;
    settings
        .set_with_source(
            "search.ranking.lexical_weight",
            json!(0.5),
            &ChangeSource::new(ChangeVia::Mike),
        )
        .await?;
    let service = harness.state.rerank_service();
    assert!(
        service.ranking().is_default(),
        "the service starts on defaults, as after a restart"
    );
    let (project, _) = seeded_documents(&harness).await?;
    let (_, events) = seed_events(&harness, project, &["turn:t"], 20).await?;
    grade_turn_found_late(&harness, &events).await?;

    let now = at(23);
    let tuned = tune_if_due(
        &harness.state.knowledge_state(),
        &harness.handle,
        window_start(now, 22),
        now,
    )
    .await?;

    assert!(matches!(tuned, Tuned::Recorded { .. }), "got {tuned:?}");
    let before: Value = sqlx::query_scalar(
        "SELECT before FROM memory.search_tuning_runs
         WHERE setting_key = 'search.ranking.lexical_weight' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(harness.handle.pool())
    .await?;
    assert_eq!(before, json!(0.5));
    let stored: Value = sqlx::query_scalar(
        "SELECT value FROM config.settings WHERE key = 'search.ranking.lexical_weight'",
    )
    .fetch_one(harness.handle.pool())
    .await?;
    assert_eq!(
        service.ranking().value("search.ranking.lexical_weight"),
        Some(stored)
    );
    harness.cleanup().await
}
