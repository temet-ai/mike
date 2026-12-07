use std::sync::Arc;

use bytes::Bytes;
use uuid::Uuid;

use super::change_record_tail::ChangeRecordTailStage;
use super::client_context::{
    ContextBlock, briefing_blocks, declare_context_client, prompt_context,
};

#[test]
fn the_briefing_hands_its_standing_protocol_over_as_a_fixed_block_of_its_own() {
    let protocol = crate::api::workspace::protocol_text(false);
    let briefing = crate::api::workspace::Briefing {
        identity: "Workspace roster.\n\nYou are session s.\n".to_owned(),
        summary: "\n".to_owned(),
        roster: "1 other session(s) registered on this project:\n- peer [live]\n\n".to_owned(),
        protocol: true,
        fleet_seat: false,
    };
    let blocks = briefing_blocks(&Uuid::new_v4().to_string(), &briefing);
    let stages: Vec<_> = blocks.iter().map(|b| b.stage).collect();
    assert_eq!(
        stages,
        [
            "workspace_protocol",
            "workspace_identity",
            "workspace_briefing"
        ]
    );
    assert!(blocks[0].text.contains(&protocol));
    assert!(!blocks[1].text.contains(&protocol));
    assert_eq!(
        blocks[2].text,
        "<system-reminder source=\"proxy-workspace-briefing\">\n1 other session(s) registered on this project:\n- peer [live]\n</system-reminder>"
    );
}
use super::self_identity::self_identity_text;
use super::stage::SelfIdentityStage;
use super::stage_test_support::{StageCtxFixture, make_ctx, user_turn_body};
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody};
use crate::state::AppState;

pub(super) async fn serve_context(state: &AppState, session: Uuid, id: &str) -> Vec<ContextBlock> {
    declare_context_client(state, id, std::iter::empty());
    prompt_context(state, session, id, "/tmp/proj").await
}

async fn state_with_identity_toggle(on: bool) -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let mut toggles = (**state.feature_toggle_overlay.load()).clone();
    toggles.self_identity_reminder = on;
    state.feature_toggle_overlay.store(Arc::new(toggles));
    Ok(state)
}

async fn apply_with_body(
    state: &AppState,
    session_id: &str,
    stage: &dyn RequestStage,
    raw: Vec<u8>,
) -> anyhow::Result<StageBody> {
    let resolved = state.resolve_session_toggles(session_id);
    let filter_cfg = FilterConfig::default();
    let snapshot = LessonSnapshot::default();
    let origin = TurnOrigin::PrimaryFirst;
    let ctx = make_ctx(StageCtxFixture {
        state,
        session_toggles: &resolved,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id,
        cwd: "proj",
        project_id: None,
        is_tool_loop: false,
        subagent_persona: None,
    });
    let mut body = StageBody::new(Bytes::from(raw), "orig".to_string());
    stage.apply(&ctx, &mut body).await;
    Ok(body)
}

async fn apply_with(
    state: &AppState,
    session_id: &str,
    stage: &dyn RequestStage,
) -> anyhow::Result<StageBody> {
    apply_with_body(state, session_id, stage, user_turn_body()?).await
}

fn body_carrying(text: &str) -> anyhow::Result<Vec<u8>> {
    Ok(serde_json::to_vec(&serde_json::json!({
        "model": "claude-sonnet-4",
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": text}, {"type": "text", "text": "q"}]},
        ],
    }))?)
}

pub(super) fn reason_code(body: StageBody) -> String {
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    manifest
        .stages
        .first()
        .map(|stage| stage.reason_code.clone())
        .unwrap_or_default()
}

#[tokio::test]
async fn prompt_context_identity_text_equals_the_stage_builder() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    let blocks = prompt_context(&state, session, &id, "/tmp/proj").await;
    assert_eq!(
        blocks,
        vec![ContextBlock {
            stage: "self_identity",
            text: self_identity_text(&id),
        }]
    );
    Ok(())
}

#[tokio::test]
async fn prompt_context_with_the_toggle_off_answers_nothing() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(false).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    assert!(
        prompt_context(&state, session, &id, "/tmp/proj")
            .await
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn prompt_context_with_client_serves_off_keeps_the_stage_in_mike() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let mut toggles = (**state.feature_toggle_overlay.load()).clone();
    toggles.client_serves_self_identity = false;
    state.feature_toggle_overlay.store(Arc::new(toggles));
    let session = Uuid::new_v4();
    let id = session.to_string();
    assert!(
        prompt_context(&state, session, &id, "/tmp/proj")
            .await
            .is_empty()
    );
    declare_context_client(&state, &id, std::iter::empty());
    assert!(!crate::client_stages::serves(
        &id,
        crate::client_stages::SELF_IDENTITY
    ));
    let body = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert!(
        body.filter_applied(),
        "mike still injects the identity text"
    );
    Ok(())
}

#[tokio::test]
async fn self_identity_stage_stands_aside_after_context_served() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    serve_context(&state, session, &id).await;
    let raw = body_carrying(&self_identity_text(&id))?;
    let body = apply_with_body(&state, &id, &SelfIdentityStage, raw).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "self_identity_served_by_client");
    Ok(())
}

#[tokio::test]
async fn self_identity_stage_stands_aside_on_a_continuation_after_context_served()
-> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    serve_context(&state, session, &id).await;
    let raw = br#"{"thread":{"type":"continue","previous_message_id":"msg_1"},"messages":[{"role":"user","content":[{"type":"text","text":"next"}]}]}"#.to_vec();
    let body = apply_with_body(&state, &id, &SelfIdentityStage, raw).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "self_identity_served_by_client");
    Ok(())
}

#[tokio::test]
async fn self_identity_stage_client_answer_missed_the_request_stands_aside() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    serve_context(&state, session, &id).await;
    let body = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "self_identity_served_by_client");
    Ok(())
}

#[tokio::test]
async fn prompt_context_after_the_proxy_sent_the_identity_leaves_it_out() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    let injected = apply_with(&state, &id, &SelfIdentityStage).await?;
    assert_eq!(reason_code(injected), "self_identity_injected");
    let blocks = prompt_context(&state, session, &id, "/tmp/proj").await;
    assert!(blocks.iter().all(|block| block.stage != "self_identity"));
    Ok(())
}

#[tokio::test]
async fn self_identity_stage_conversation_already_carries_the_id_stands_aside() -> anyhow::Result<()>
{
    let state = state_with_identity_toggle(true).await?;
    let id = Uuid::new_v4().to_string();
    let raw = body_carrying(&self_identity_text(&id))?;
    let body = apply_with_body(&state, &id, &SelfIdentityStage, raw).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "self_identity_already_in_conversation");
    Ok(())
}

#[tokio::test]
async fn self_identity_stage_still_injects_for_a_session_that_never_asked() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let asked = Uuid::new_v4();
    serve_context(&state, asked, &asked.to_string()).await;
    let other = Uuid::new_v4().to_string();
    let body = apply_with(&state, &other, &SelfIdentityStage).await?;
    assert!(body.filter_applied());
    assert_eq!(reason_code(body), "self_identity_injected");
    Ok(())
}

#[tokio::test]
async fn change_record_tail_stage_stands_aside_for_a_served_session() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(false).await?;
    let id = Uuid::new_v4().to_string();
    crate::client_stages::declare(&id, &[crate::client_stages::CHANGE_RECORD_TAIL]);
    let body = apply_with(&state, &id, &ChangeRecordTailStage).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "change_record_tail_served_by_client");
    Ok(())
}

fn thread_request(thread: &str, text: &str) -> Vec<u8> {
    serde_json::json!({
        "thread": {"type": thread},
        "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
    })
    .to_string()
    .into_bytes()
}

#[tokio::test]
async fn prompt_context_gives_the_identity_once_per_thread_root() -> anyhow::Result<()> {
    let state = state_with_identity_toggle(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    let has_identity =
        |blocks: &[ContextBlock]| blocks.iter().any(|block| block.stage == "self_identity");
    assert!(has_identity(
        &prompt_context(&state, session, &id, "/tmp/proj").await
    ));
    assert!(
        !has_identity(&prompt_context(&state, session, &id, "/tmp/proj").await),
        "handed out and not yet carried, the identity is not handed out twice"
    );
    let carried = thread_request("create", &self_identity_text(&id).replace('<', "&lt;"));
    crate::held_blocks::observe(&id, 900, &carried, &carried);
    assert!(!has_identity(
        &prompt_context(&state, session, &id, "/tmp/proj").await
    ));
    let compacted = thread_request(
        "create",
        "This session is being continued from a previous conversation that ran out of context.",
    );
    crate::held_blocks::observe(&id, 950, &compacted, &compacted);
    assert!(
        has_identity(&prompt_context(&state, session, &id, "/tmp/proj").await),
        "the compaction's new thread root does not hold the identity"
    );
    Ok(())
}
