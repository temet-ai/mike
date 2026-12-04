use std::sync::Arc;

use bytes::Bytes;
use uuid::Uuid;

use super::client_context::{ContextBlock, findings_ready_for, prompt_context};
use super::client_context_tests::{reason_code, serve_context};
use super::formatter::build_reminder_text;
use super::stage::RemindersStage;
use super::stage_test_support::{
    StageCtxFixture, make_ctx, mk_finding, sample_request, user_turn_body,
};
use super::{RemindersConfig, RemindersOutcome, apply_reminders};
use crate::analysis::{AnalysisConfig, AnalyzerRegistry};
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody};
use crate::state::AppState;
use crate::store::models::{Diagnostic, RequestId};
use crate::store::updater::run_analysis_and_notify;

async fn state_with_reminders(on: bool) -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let mut toggles = (**state.feature_toggle_overlay.load()).clone();
    toggles.reminders = on;
    state.feature_toggle_overlay.store(Arc::new(toggles));
    Ok(state)
}

async fn seed_findings(state: &AppState, session_id: &str, raw_id: u64, findings: Vec<Diagnostic>) {
    let mut req = sample_request(RequestId::from_raw(raw_id), session_id);
    req.diagnostics = findings;
    state.store.write().await.insert(req);
}

fn findings_block(blocks: &[ContextBlock]) -> Option<&ContextBlock> {
    blocks.iter().find(|block| block.stage == "reminders")
}

async fn apply_reminders_stage(state: &AppState, session_id: &str) -> anyhow::Result<StageBody> {
    let mut toggles = (*state.resolve_session_toggles(session_id)).clone();
    toggles.reminders = true;
    let filter_cfg = FilterConfig::default();
    let snapshot = LessonSnapshot::default();
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id,
        project_path: "proj",
        is_tool_loop: false,
        subagent_persona: None,
    });
    let mut body = StageBody::new(Bytes::from(user_turn_body()?), "orig".to_string());
    RemindersStage.apply(&ctx, &mut body).await;
    Ok(body)
}

#[tokio::test]
async fn findings_block_text_equals_build_reminder_text_for_the_same_findings() -> anyhow::Result<()>
{
    let state = state_with_reminders(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    let findings = vec![mk_finding(
        "comprehensive solution",
        "no MVP without ask",
        0,
    )];
    seed_findings(&state, &id, 41, findings.clone()).await;
    let blocks = prompt_context(&state, session, &id, "/tmp/proj").await;
    let expected = build_reminder_text(&findings)
        .ok_or_else(|| anyhow::anyhow!("findings must render a reminder"))?;
    let block = findings_block(&blocks).ok_or_else(|| anyhow::anyhow!("no reminders block"))?;
    assert_eq!(block.text, expected);
    Ok(())
}

#[tokio::test]
async fn findings_block_is_absent_when_the_reminders_toggle_is_off() -> anyhow::Result<()> {
    let state = state_with_reminders(false).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    seed_findings(
        &state,
        &id,
        42,
        vec![mk_finding(
            "comprehensive solution",
            "no MVP without ask",
            0,
        )],
    )
    .await;
    let blocks = prompt_context(&state, session, &id, "/tmp/proj").await;
    assert!(findings_block(&blocks).is_none());
    Ok(())
}

#[tokio::test]
async fn reminders_stage_stands_aside_after_context_served() -> anyhow::Result<()> {
    let state = state_with_reminders(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    seed_findings(
        &state,
        &id,
        43,
        vec![mk_finding(
            "comprehensive solution",
            "no MVP without ask",
            0,
        )],
    )
    .await;
    serve_context(&state, session, &id).await;
    let body = apply_reminders_stage(&state, &id).await?;
    assert!(!body.filter_applied());
    assert_eq!(reason_code(body), "reminders_served_by_client");
    Ok(())
}

#[tokio::test]
async fn reminders_stage_still_injects_for_a_session_that_never_asked() -> anyhow::Result<()> {
    let state = state_with_reminders(true).await?;
    let asked = Uuid::new_v4();
    seed_findings(
        &state,
        &asked.to_string(),
        44,
        vec![mk_finding("for now", "There is no 'later'", 0)],
    )
    .await;
    serve_context(&state, asked, &asked.to_string()).await;
    let other = Uuid::new_v4().to_string();
    seed_findings(
        &state,
        &other,
        45,
        vec![mk_finding(
            "comprehensive solution",
            "no MVP without ask",
            0,
        )],
    )
    .await;
    let body = apply_reminders_stage(&state, &other).await?;
    assert!(body.filter_applied());
    assert!(String::from_utf8_lossy(body.body()).contains("comprehensive solution"));
    assert_eq!(reason_code(body), "diagnostic_reminder_injected");
    Ok(())
}

#[tokio::test]
async fn apply_reminders_carries_only_the_findings_block() -> anyhow::Result<()> {
    let state = state_with_reminders(true).await?;
    let id = Uuid::new_v4().to_string();
    let findings = vec![mk_finding("for now", "There is no 'later'", 0)];
    seed_findings(&state, &id, 46, findings.clone()).await;
    let toggles = state.resolve_session_toggles(&id);
    let reminders = toggles
        .features
        .get::<crate::features_settings::RemindersOverlay>();
    let cfg = RemindersConfig {
        enabled: toggles.reminders,
        inject_lessons: reminders.inject_lessons,
        max_lessons_to_inject: reminders.max_lessons_to_inject,
    };
    let raw = user_turn_body()?;
    let push_deps = super::test_support::noop_push_deps();
    let outcome = apply_reminders(
        &raw,
        &id,
        &state.store,
        &cfg,
        RequestId::from_raw(1),
        &push_deps,
    )
    .await;
    let RemindersOutcome::Appended {
        body,
        reminder_text,
        source_finding_ids,
        source_request_id,
    } = outcome
    else {
        anyhow::bail!("expected the findings to be appended");
    };
    let expected = build_reminder_text(&findings)
        .ok_or_else(|| anyhow::anyhow!("findings must render a reminder"))?;
    assert_eq!(reminder_text, expected);
    assert_eq!(source_request_id, 46);
    assert_eq!(source_finding_ids, vec![0]);
    let text = String::from_utf8_lossy(&body);
    let escaped = serde_json::to_string(&expected)?;
    assert!(text.contains(escaped.trim_matches('"')));
    assert!(!text.contains("proxy-lessons"));
    Ok(())
}

#[tokio::test]
async fn findings_ready_is_false_while_the_latest_request_is_unanalysed() -> anyhow::Result<()> {
    let state = state_with_reminders(true).await?;
    let id = Uuid::new_v4().to_string();
    seed_findings(&state, &id, 9001, Vec::new()).await;
    assert!(!findings_ready_for(&state, &id).await);
    Ok(())
}

#[tokio::test]
async fn findings_ready_turns_true_once_analysis_completes_with_no_findings() -> anyhow::Result<()>
{
    let state = state_with_reminders(true).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    seed_findings(&state, &id, 9002, Vec::new()).await;
    let registry = Arc::new(arc_swap::ArcSwap::from_pointee(
        AnalyzerRegistry::with_defaults(&AnalysisConfig::default())?,
    ));
    let (tx, _rx) = tokio::sync::broadcast::channel(8);
    state.store.write().await.set_analysis(registry, tx);
    run_analysis_and_notify(
        &state.store,
        RequestId::from_raw(9002),
        "plain text with nothing to flag",
    )
    .await;
    assert!(findings_ready_for(&state, &id).await);
    let blocks = prompt_context(&state, session, &id, "/tmp/proj").await;
    assert!(findings_block(&blocks).is_none());
    Ok(())
}

#[test]
fn client_text_reached_continue_body_with_marker_in_earlier_turn_is_true() -> anyhow::Result<()> {
    let marker = "proxy-workspace-briefing";
    let earlier = crate::reminders::test_support::earlier_from_messages(&[serde_json::json!({
        "role": "user",
        "content": [{"type": "text", "text": format!("<system-reminder source=\"{marker}\">roster</system-reminder>")}]
    })])?;
    let body = serde_json::to_vec(&serde_json::json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": "next"}]}]
    }))?;
    assert!(super::client_context::client_text_reached(
        &body, marker, &earlier
    ));
    assert!(!super::client_context::client_text_reached(
        &body,
        marker,
        &crate::conversation::WHOLE_BODY
    ));
    assert!(!super::client_context::client_text_reached(
        &body, "", &earlier
    ));
    Ok(())
}
