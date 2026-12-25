use chrono::Utc;
use serde_json::json;

use super::worker::run_pass;
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::test_support::TestDb;

#[tokio::test]
async fn labels_are_written_while_the_decisions_loop_is_off() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let persist = db.persist().await?;
    persist
        .upsert_setting("decisions_loop.enabled", &json!(false))
        .await?;
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, answers, applied)
         VALUES ('prod_detect', 'on', 'test_v1', 'h', 'typesafe/jev-1.14',
                 '{\"message\": \"continue\", \"message_chars\": 8}', '{}', '{}', 'ok',
                 '{\"only_nudge\": {\"type\": \"noul\", \"noul\": 0.9}}', 'sent')",
    )
    .execute(persist.pool())
    .await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());

    let pass = run_pass(&state, &persist, Utc::now()).await;

    assert_eq!((pass.synced, pass.errors.len()), (1, 0));
    let writer: String = sqlx::query_scalar(
        "SELECT writer FROM decisions.labels WHERE point = 'prod_detect' AND is_right",
    )
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(writer, "code");
    persist.pool().close().await;
    db.cleanup().await
}
