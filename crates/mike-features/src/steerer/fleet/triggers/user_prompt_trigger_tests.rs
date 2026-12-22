use std::sync::Arc;

use arc_swap::ArcSwap;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

use super::super::context::{EvalTarget, FleetCtx};
use super::user_prompt_trigger::{Recorded, record_prompt};
use crate::config::steerer::SteererConfig;
use crate::llm::OpenRouterClient;
use crate::steerer::registry::SteererRegistry;
use crate::store::RequestStore;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project_named};
use crate::store::retention::RetentionPolicy;

const LOOP_WAKEUP_PROMPT: &str = "check your mailbox and continue";
const GENUINE_PROMPT: &str = "please add a retry to the http client";

async fn ledger_row_count(pool: &sqlx::PgPool, session_uuid: uuid::Uuid) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory.ask_ledger_entries e
           JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session_uuid)
    .fetch_one(pool)
    .await?)
}

async fn run_user_prompt_trigger(prompt: &str) -> anyhow::Result<Option<i64>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let handle = db.persist().await?;
    let project_id = seed_project_named(handle.pool(), "/tmp/user-prompt-guard", "g").await?;
    let session_uuid = uuid::Uuid::new_v4();
    let session_id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
         VALUES ($1, $2, NOW(), NOW(), 'interactive', 'entrypoint_cli') RETURNING id",
    )
    .bind(session_uuid)
    .bind(project_id)
    .fetch_one(handle.pool())
    .await?;

    let store = Arc::new(RwLock::new(RequestStore::new(RetentionPolicy::default())));
    let llm = OpenRouterClient::new(
        "sk-test".to_string(),
        "test-model".to_string(),
        Some("http://127.0.0.1:1".to_string()),
        None,
    )?;
    let ctx = FleetCtx {
        event_tx: tokio::sync::broadcast::channel(16).0,
        store,
        persist: Some(handle.clone()),
        steerer_registry: Arc::new(ArcSwap::from_pointee(SteererRegistry::default())),
        llm,
        key_slot: Arc::new(ArcSwap::from_pointee(Some(secrecy::SecretString::new(
            "sk-test".to_string().into(),
        )))),
        toggles: crate::mike_state::InForce::default(),
        config: SteererConfig::default(),
        shutdown: CancellationToken::new(),
        remote_control_streams: crate::proxy::remote_control::ReplyStreams::default(),
        injection_gate: Arc::new(crate::injection::InjectionGate),
        settings: crate::mike_state::InForce::default(),
    };
    crate::session_state::actors::calls::forget(session_id);
    let target = EvalTarget::from_raw(session_uuid.to_string(), 700_001);
    let recorded = record_prompt(&ctx, &target, session_uuid, session_id, prompt).await?;
    assert_eq!(recorded == Recorded::Prompt, prompt == GENUINE_PROMPT);

    let rows = ledger_row_count(handle.pool(), session_uuid).await?;
    handle.pool().close().await;
    db.cleanup().await?;
    Ok(Some(rows))
}

#[tokio::test]
async fn user_prompt_trigger_skips_loop_wakeup_template_and_appends_no_ledger_row()
-> anyhow::Result<()> {
    let Some(rows) = run_user_prompt_trigger(LOOP_WAKEUP_PROMPT).await? else {
        return Ok(());
    };
    assert_eq!(
        rows, 0,
        "a loop-wakeup template must not enter the ask ledger"
    );
    Ok(())
}

#[tokio::test]
async fn user_prompt_trigger_skips_the_text_of_a_loaded_skill() -> anyhow::Result<()> {
    let Some(rows) = run_user_prompt_trigger(
        "Base directory for this skill: /home/u/.claude/skills/deploy\n\n# Deploy",
    )
    .await?
    else {
        return Ok(());
    };
    assert_eq!(rows, 0, "no person typed the text of a skill");
    Ok(())
}

#[tokio::test]
async fn user_prompt_trigger_appends_ledger_row_for_genuine_prompt() -> anyhow::Result<()> {
    let Some(rows) = run_user_prompt_trigger(GENUINE_PROMPT).await? else {
        return Ok(());
    };
    assert_eq!(rows, 1, "a genuine prompt must enter the ask ledger");
    Ok(())
}
