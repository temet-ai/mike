use anyhow::Context;
use chrono::Duration;

use super::*;
use crate::actor_scope::ActorScope;
use crate::eval::run::runner_tests::{leave_out_one_turn, openrouter, seed};
use crate::judge_worker::session_end::rejudge;
use crate::judge_worker::session_end::rubric::RUBRIC_ID;
use crate::store::persistence::session_end::SessionRejudgeWindow;
use crate::store::persistence::test_support;

const MODEL: &str = "test/model";

fn config() -> SessionJudgeV3Config {
    SessionJudgeV3Config {
        model: MODEL.to_owned(),
        reasoning_effort: None,
        max_output_tokens: None,
        rubric_id: RUBRIC_ID,
        digest_budget_chars: 1_000,
        default_rules: Vec::new(),
    }
}

async fn to_rejudge(persist: &PersistHandle, bundle_id: i64) -> anyhow::Result<usize> {
    let now = Utc::now();
    let window = SessionRejudgeWindow {
        bundle_id,
        since: now - Duration::days(1),
        until: now + Duration::days(1),
        judge_model: MODEL,
    };
    let scope = ActorScope::of(&rejudge::POLICY, now);
    let found = persist
        .eval()
        .session_rejudge_candidates(&window, 10, &scope)
        .await?;
    Ok(found.len())
}

#[tokio::test]
async fn session_evaluation_takes_no_session_with_a_turn_left_out() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    seed(&persist, 2).await?;
    let cfg = config();
    let bundle_id = persist
        .eval()
        .create_candidate_bundle("session_judge", "", &cfg.to_bundle_components())
        .await?;
    assert_eq!(to_rejudge(&persist, bundle_id).await?, 1);
    leave_out_one_turn(&persist).await?;
    assert_eq!(to_rejudge(&persist, bundle_id).await?, 0);

    let (end_turn_id, session_id): (i64, i64) =
        sqlx::query_as("SELECT id, session_id FROM memory.operator_turns ORDER BY id DESC LIMIT 1")
            .fetch_one(persist.pool())
            .await?;
    let item = SessionEndLabelItem {
        end_turn_id,
        session_id,
        label_id: 1,
        label: "done".to_owned(),
        tier: "gold".to_owned(),
        closed_at: None,
        session_uuid: String::new(),
    };
    let request = SessionEndRunRequest {
        bundle_id,
        cfg,
        split: "dev".to_owned(),
        tiers: vec!["gold".to_owned()],
        labels_as_of: Utc::now(),
        purpose: "measure".to_owned(),
        repeat_of: None,
        max_usd: 1.0,
        limit: None,
        dry_run: false,
    };
    let (server, llm) = openrouter().await?;
    let result = judge_item(&persist, &llm, &request, &item).await;
    assert_eq!(result.outcome, "skipped_unresolved");
    let sent = server
        .received_requests()
        .await
        .context("request capture")?;
    assert!(sent.is_empty(), "one turn left out keeps the session back");
    persist.pool().close().await;
    db.cleanup().await?;
    Ok(())
}
