use bytes::Bytes;
use chrono::Utc;
use uuid::Uuid;

use super::super::mutation_stages::{MutationStageParams, run_mutation_stages};
use crate::config::ProxyConfig;
use crate::extract::signals::RequestSignals;
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};
use mike_base::mike_state::boot::set_current_boot;
use mike_base::session_state::actors::calls::views_for;
use mike_base::session_state::contexts::{ClientCause, ClientEvent, Reporter};
use mike_base::session_state::current;

fn request_body() -> Bytes {
    Bytes::from_static(
        br#"{"model":"claude-opus-5","stream":true,"system":[{"type":"text","text":"You are Claude Code."}],"messages":[{"role":"user","content":[{"type":"text","text":"stamp me"}]}]}"#,
    )
}

#[tokio::test]
async fn request_manifest_carries_state_stamp() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), "/state-stamp-db/project").await?;
    let session = Uuid::new_v4();
    let session_id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
         VALUES ($1, $2, now() - interval '1 hour', now(), 'fleet_seat', 'launch_seat') RETURNING id",
    )
    .bind(session)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    let event = ClientEvent {
        event_id: Uuid::new_v4(),
        at: Utc::now(),
    };
    let context = persist
        .record_context_start(session_id, ClientCause::Compacted, Reporter::Tether, event)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the report writes a context row"))?;
    current::remember(&session.to_string(), context.clone());
    views_for(&persist, &[session_id]).await;
    set_current_boot(9_001);

    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist);
    state.in_force.set_version_for_tests(77);
    let body = request_body();
    let (parts, ()) = axum::http::Request::builder()
        .method("POST")
        .uri("https://api.anthropic.com/v1/messages")
        .header("x-claude-code-session-id", session.to_string())
        .body(())?
        .into_parts();
    let signals = RequestSignals::from_parts_and_body(&parts, &body, &state)
        .await
        .map_err(|miss| anyhow::anyhow!("no signals: {miss:?}"))?;
    let toggles = state.resolve_session_toggles(&session.to_string());
    let outcome = run_mutation_stages(MutationStageParams {
        state: &state,
        body_bytes: &body,
        session_toggles: &toggles,
        signals: &signals,
        request_id: RequestId::next(),
    })
    .await;
    let manifest = outcome.manifest.finish(String::new());
    db.cleanup().await?;

    let stamp = manifest
        .state
        .ok_or_else(|| anyhow::anyhow!("the manifest carries no state stamp"))?;
    assert_eq!(stamp.settings_version, Some(77));
    assert_eq!(stamp.boot_generation, Some(9_001));
    assert_eq!(stamp.session_kind.as_deref(), Some("fleet_seat"));
    assert_eq!(stamp.kind_rule.as_deref(), Some("launch_seat"));
    assert_eq!(stamp.context_id, Some(context.id));
    Ok(())
}
