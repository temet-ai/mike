use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::second_judge::{SecondPass, run};
use crate::llm::OpenRouterClient;
use crate::store::persistence::PersistHandle;
use crate::store::test_support::TestDb;

pub(super) async fn seed_authors(persist: &PersistHandle, count: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, answers, thresholds, applied)
         SELECT 'change_author', 'on', 'test_v1', 'h', 'typesafe/jev-1.14', jsonb_build_object('n', n),
                '{\"who\": {\"type\": \"choice\", \"instructions\": \"\",
                            \"criteria\": {\"s1\": \"one\", \"unknown\": \"none\"}},
                  \"writes\": {\"type\": \"noul\", \"instructions\": \"\",
                               \"criteria\": {\"true\": \"\", \"false\": \"\"}}}',
                '{}', 'ok',
                '{\"who\": {\"type\": \"choice\", \"choice\": \"s1\", \"probabilities\": {\"s1\": 0.9}},
                  \"writes\": {\"type\": \"noul\", \"noul\": 0.9}}',
                '{\"writes_at\": 0.7, \"pick_at\": 0.6}', 'none'
           FROM generate_series(1, $1) AS n",
    )
    .bind(count)
    .execute(persist.pool())
    .await?;
    Ok(())
}

pub(super) async fn model_answering(
    content: serde_json::Value,
) -> anyhow::Result<(MockServer, OpenRouterClient)> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{"message": {"content": content.to_string()}}],
        })))
        .mount(&server)
        .await;
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "test/model".to_owned(),
        Some(server.uri()),
        None,
    )?;
    Ok((server, client))
}

async fn labels(persist: &PersistHandle) -> anyhow::Result<Vec<(bool, String)>> {
    Ok(sqlx::query_as(
        "SELECT is_right, writer FROM decisions.labels
          WHERE point = 'change_author' AND not_by_jev",
    )
    .fetch_all(persist.pool())
    .await?)
}

#[tokio::test]
async fn a_pass_labels_one_call_per_point_until_the_days_allowance_is_used() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    seed_authors(&persist, 5).await?;
    let (_server, judge) = model_answering(json!({"who": "s1", "writes": true})).await?;
    let one = SecondPass {
        labelled: 1,
        ..SecondPass::default()
    };
    assert_eq!(run(&persist, &judge, 2).await?, one);
    assert_eq!(run(&persist, &judge, 2).await?, one);
    assert_eq!(run(&persist, &judge, 2).await?, SecondPass::default());
    let right = (true, "claude".to_owned());
    assert_eq!(labels(&persist).await?, [right.clone(), right]);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn an_answer_outside_the_schema_leaves_no_label() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    seed_authors(&persist, 1).await?;
    let (_server, judge) = model_answering(json!({"somebody": "s1"})).await?;
    let pass = run(&persist, &judge, 5).await?;
    assert_eq!((pass.labelled, pass.failed), (0, 1));
    assert!(labels(&persist).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn no_call_of_a_session_a_program_drives_is_drawn() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    seed_authors(&persist, 3).await?;
    sqlx::query(
        "WITH job AS (
             INSERT INTO sessions.sessions
                    (session_uuid, project_id, launcher, launcher_rule, first_seen, last_seen)
             VALUES (gen_random_uuid(), projects.sentinel_id(), 'mike_job', 'header', now(), now())
             RETURNING id)
         UPDATE decisions.records SET session_id = job.id FROM job",
    )
    .execute(persist.pool())
    .await?;
    let (_server, judge) = model_answering(json!({"who": "s1", "writes": true})).await?;
    assert_eq!(run(&persist, &judge, 5).await?, SecondPass::default());
    assert!(labels(&persist).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}
