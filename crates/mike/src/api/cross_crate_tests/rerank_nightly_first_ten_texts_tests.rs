use crate::store::persistence::knowledge_repo::KnowledgePersist as _;

use serde_json::{Value, json};

use crate::api::cross_crate_tests::rerank_nightly_first_ten_tests::{
    PROMPT, session_with_turn, unused_search,
};
use crate::api::cross_crate_tests::rerank_nightly_worker_tests::{
    AlwaysIdle, at, seeded_documents,
};
use crate::api::rerank_search::harness::Harness;
use crate::rerank_nightly::grade::GRADER;
use crate::rerank_nightly::{night_pass, quiet_budget};
use crate::store::persistence::search_grades::NewGrade;

const PASSAGE: &str = "the deploy flushes the cache, so the first requests after it miss";
const SHOWN: &str = "cache misses after a deploy come from the flushed store";

async fn embed_passage(harness: &Harness, reference: &str) -> anyhow::Result<()> {
    let state: i64 = sqlx::query_scalar(
        "INSERT INTO memory.knowledge_embedding_state
                (source_kind, source_id, model_key, completed_at, reference)
         VALUES (split_part($1, ':', 1), 4000000000000000 + floor(random() * 1e15)::bigint,
                 'test-model', now(), $1)
         RETURNING id",
    )
    .bind(reference)
    .fetch_one(harness.handle.pool())
    .await?;
    let mut axis = vec!["0"; 768];
    axis[0] = "1";
    sqlx::query(
        "INSERT INTO memory.knowledge_embedding_chunks (state_id, ordinal, body, embedding)
         VALUES ($1, 0, $2, $3::text::public.vector)",
    )
    .bind(state)
    .bind(PASSAGE)
    .bind(format!("[{}]", axis.join(",")))
    .execute(harness.handle.pool())
    .await?;
    Ok(())
}

async fn stored_first_ten(harness: &Harness, event: i64) -> anyhow::Result<(Value, i16)> {
    Ok(
        sqlx::query_as("SELECT first_ten, grader FROM memory.search_grades WHERE event_id = $1")
            .bind(event)
            .fetch_one(harness.handle.pool())
            .await?,
    )
}

async fn boot() -> anyhow::Result<Harness> {
    let harness = Harness::boot().await?;
    harness.enable_rerank(2_000);
    harness.reranker_prefers_later_documents(None).await;
    harness
        .state
        .rerank_service()
        .apply_setting("rerank.rescue_score", &json!(0.025));
    Ok(harness)
}

#[tokio::test]
async fn night_pass_scores_a_first_ten_result_the_rerun_misses_from_its_passage_or_shown_text()
-> anyhow::Result<()> {
    let harness = boot().await?;
    let (project, own) = seeded_documents(&harness).await?;
    let (_, other) = seeded_documents(&harness).await?;
    anyhow::ensure!(
        !own.is_empty() && !other.is_empty(),
        "both projects need documents"
    );
    embed_passage(&harness, &other[0]).await?;
    let session = session_with_turn(&harness, project).await?;
    let returned = json!([
        {"reference": own[0], "score": 0.9},
        {"reference": other[0], "score": 0.8},
        {"reference": "note:7dfa15a5-eb98-4e49-9b97-4823f93f5dc6", "score": 0.7, "shown": SHOWN},
        {"reference": "lesson:gone", "score": 0.1, "shown": "  "}
    ]);
    let event = unused_search(&harness, Some(session), &returned).await?;
    let budget = quiet_budget(&harness.state.knowledge_state());

    let pass = night_pass(
        &harness.state.knowledge_state(),
        &harness.handle,
        &budget,
        at(23),
        &AlwaysIdle,
    )
    .await;

    assert_eq!(pass.graded, 1);
    let (first_ten, grader) = stored_first_ten(&harness, event).await?;
    assert_eq!(grader, GRADER);
    for position in [1, 2] {
        assert!(
            first_ten[position]["query_score"].is_number(),
            "{first_ten}"
        );
        assert!(first_ten[position]["turn_score"].is_number(), "{first_ten}");
        assert!(first_ten[position]["relevant"].is_boolean(), "{first_ten}");
    }
    assert_eq!(first_ten[3]["relevant"], Value::Null);
    let sent = harness.rerank_requests().await?;
    let rescored = sent
        .iter()
        .find(|request| {
            request["query"] == json!("cache") && request["documents"] == json!([PASSAGE, SHOWN])
        })
        .ok_or_else(|| anyhow::anyhow!("the passage and shown text were not scored: {sent:?}"))?;
    assert_eq!(rescored["documents"].as_array().map(Vec::len), Some(2));
    let turn_call = sent
        .iter()
        .find(|request| {
            request["query"]
                .as_str()
                .is_some_and(|q| q.contains(PROMPT))
        })
        .ok_or_else(|| anyhow::anyhow!("no rerank call carried the turn's prompt: {sent:?}"))?;
    assert_eq!(turn_call["documents"].as_array().map(Vec::len), Some(3));
    harness.cleanup().await
}

#[tokio::test]
async fn night_pass_grades_again_a_search_an_older_grader_graded() -> anyhow::Result<()> {
    let harness = boot().await?;
    let (project, own) = seeded_documents(&harness).await?;
    let session = session_with_turn(&harness, project).await?;
    let returned = json!([{"reference": own[0], "score": 0.9}]);
    let event = unused_search(&harness, Some(session), &returned).await?;
    let unscored = json!([{"reference": own[0], "position": 1, "query_score": null,
        "turn_score": null, "relevant": null}]);
    harness
        .handle
        .knowledge()
        .insert_search_grade(&NewGrade {
            event_id: event,
            candidates: &json!([]),
            used_references: &[],
            plain_positions: &[],
            reranked_positions: &[],
            first_ten: &unscored,
            turn_prompt: None,
            relevant_references: &[],
            grader: GRADER - 1,
        })
        .await?;
    let budget = quiet_budget(&harness.state.knowledge_state());

    let pass = night_pass(
        &harness.state.knowledge_state(),
        &harness.handle,
        &budget,
        at(23),
        &AlwaysIdle,
    )
    .await;

    assert_eq!(pass.graded, 1);
    let (first_ten, grader) = stored_first_ten(&harness, event).await?;
    assert_eq!(grader, GRADER);
    assert!(first_ten[0]["query_score"].is_number(), "{first_ten}");
    harness.cleanup().await
}
