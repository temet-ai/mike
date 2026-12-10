use tokio_util::task::TaskTracker;

use super::PersistLlmUsageSink;
use crate::config::ProxyConfig;
use crate::llm::{LlmCallOutcome, LlmCallRecord, LlmRole, LlmUsageSink};
use crate::mike_state::InForce;
use crate::mike_state::boot::set_current_boot;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn record(model: &str) -> LlmCallRecord {
    LlmCallRecord {
        role: LlmRole::SessionJudge,
        model: model.to_owned(),
        generation_id: None,
        prompt_tokens: Some(1),
        completion_tokens: Some(1),
        reasoning_tokens: None,
        cached_tokens: None,
        cost_usd: None,
        latency_ms: Some(5),
        outcome: LlmCallOutcome::Ok,
        http_status: Some(200),
        session_id: None,
        steerer_id: None,
        operator_turn_id: None,
        actor: Some("session_judge"),
        request_body: None,
        response_body: None,
    }
}

#[tokio::test]
async fn llm_call_record_carries_boot_and_settings_version() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let in_force = InForce::from_config(&ProxyConfig::for_tests_in_memory());
    in_force.set_version_for_tests(4_242);
    persist.attach_in_force(&in_force);
    set_current_boot(31_337);
    let tracker = TaskTracker::new();
    let sink = PersistLlmUsageSink::new(persist.clone(), tracker.clone()).await;
    let model = format!("stamp-test-{}", uuid::Uuid::new_v4());

    sink.record(record(&model));
    tracker.close();
    tracker.wait().await;
    let row: (Option<i64>, Option<i64>) =
        sqlx::query_as("SELECT boot_id, settings_version FROM llm.calls WHERE model = $1")
            .bind(&model)
            .fetch_one(persist.pool())
            .await?;
    db.cleanup().await?;

    assert_eq!(row, (Some(31_337), Some(4_242)));
    Ok(())
}
