use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use uuid::Uuid;

use super::{Rows, Stalls};
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::stage::FilterStage;
use crate::filter::{FilterAction, FilterConfig, FilterKind, FilterRule, RuleSource};
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::state::AppState;
use crate::state_store::{Primed, REQUEST_PRIME_BUDGET, prime_session, session_memos};
use crate::store::models::RequestId;

pub(crate) fn append_rule(id: i64) -> FilterRule {
    FilterRule {
        id,
        uuid: Uuid::new_v4(),
        kind: FilterKind::TextSubstring,
        value: "project guidance".to_owned(),
        enabled: true,
        source: RuleSource::Ui,
        updated_at: chrono::Utc::now(),
        sort_order: 0,
        action: FilterAction::Append,
        text: Some(" EXTRA".to_owned()),
        trigger_token: None,
        inject_text: None,
        project_path: None,
        project_id: None,
        project_uuid: None,
        style_override: false,
        title: None,
    }
}

pub(crate) fn claude_code_body() -> Bytes {
    Bytes::from_static(
        br#"{"model":"claude-opus-5","messages":[{"role":"user","content":"hi"}],"system":[{"type":"text","text":"x-anthropic-billing-header: cch=aaa"},{"type":"text","text":"You are Claude Code."},{"cache_control":{"scope":"global","ttl":"1h","type":"ephemeral"},"type":"text","text":"main prompt"},{"cache_control":{"ttl":"1h","type":"ephemeral"},"type":"text","text":"project guidance here"}]}"#,
    )
}

pub(crate) struct FilterRun {
    pub enabled: bool,
    pub bytes: Bytes,
    pub reason: Option<String>,
}

pub(crate) async fn run_filter(
    state: &AppState,
    session: &str,
    cfg: &FilterConfig,
    turn_origin: TurnOrigin,
) -> FilterRun {
    run_for_project(state, session, cfg, turn_origin, None).await
}

pub(crate) async fn run_for_project(
    state: &AppState,
    session: &str,
    cfg: &FilterConfig,
    turn_origin: TurnOrigin,
    project_id: Option<i64>,
) -> FilterRun {
    let toggles = state.resolve_session_toggles(session);
    let lessons = LessonSnapshot::default();
    let ctx = StageContext {
        state,
        session_toggles: &toggles,
        filter_cfg: cfg,
        lesson_snapshot: &lessons,
        session_id: session,
        cwd: "",
        project_id,
        turn_origin: &turn_origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    let enabled = FilterStage.enabled(&ctx);
    let mut body = StageBody::new(claude_code_body(), "orig".to_owned());
    if enabled {
        FilterStage.apply(&ctx, &mut body).await;
    }
    let parts = body.into_parts();
    let reason = parts
        .manifest
        .finish(String::new())
        .stages
        .into_iter()
        .find(|entry| entry.stage == "filter")
        .map(|entry| entry.reason_code);
    FilterRun {
        enabled,
        bytes: parts.body,
        reason,
    }
}

pub(crate) async fn filtered_then_restarted(
    state: &AppState,
    session: &str,
    cfg: &FilterConfig,
) -> anyhow::Result<FilterRun> {
    session_memos().install_source(Arc::new(Rows::default()));
    assert_eq!(
        prime_session(session, Duration::from_secs(1)).await,
        Primed::Loaded
    );
    let first = run_filter(state, session, cfg, TurnOrigin::PrimaryFirst).await;
    assert_eq!(first.reason.as_deref(), Some("filter_rule_matched"));
    assert!(state.system_replay.has(session));

    session_memos().forget_all();
    session_memos().install_source(Arc::new(Stalls));
    tokio::time::pause();
    assert_eq!(
        prime_session(session, REQUEST_PRIME_BUDGET).await,
        Primed::TimedOut
    );
    tokio::time::resume();
    assert!(!state.system_replay.has(session));
    assert!(!state.system_replay.is_unfiltered(session));
    Ok(first)
}

#[tokio::test]
async fn filter_replay_unknown_takes_recover() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session = Uuid::new_v4().to_string();
    let cfg = FilterConfig {
        rules: vec![append_rule(62)],
    };
    let first = filtered_then_restarted(&state, &session, &cfg).await?;
    assert!(String::from_utf8_lossy(&first.bytes).contains("project guidance EXTRA here"));

    let later = run_filter(&state, &session, &cfg, TurnOrigin::Primary).await;
    assert!(later.enabled);
    assert_eq!(later.reason.as_deref(), Some("filter_not_in_force"));
    assert_eq!(later.bytes, claude_code_body());
    assert!(state.system_replay.is_unfiltered(&session));
    Ok(())
}
