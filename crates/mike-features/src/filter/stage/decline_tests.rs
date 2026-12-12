use bytes::Bytes;

use super::FilterStage;
use crate::extract::request::TurnOrigin;
use crate::filter::{FilterAction, FilterConfig, FilterKind, FilterRule, RuleSource};
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::store::models::RequestId;
use crate::wire::manifest::StageOutcome;

const BODY: &[u8] = br#"{"system":[{"type":"text","text":"hello"}]}"#;

fn drop_rule(id: i64, tag: &str, project_id: Option<i64>) -> FilterRule {
    FilterRule {
        id,
        uuid: uuid::Uuid::new_v4(),
        kind: FilterKind::XmlTag,
        value: tag.to_string(),
        enabled: true,
        source: RuleSource::Ui,
        updated_at: chrono::Utc::now(),
        sort_order: 0,
        action: FilterAction::Drop,
        text: None,
        trigger_token: None,
        inject_text: None,
        project_path: None,
        project_id,
        project_uuid: None,
        style_override: false,
        title: None,
    }
}

async fn decline_reason(filter_cfg: FilterConfig) -> anyhow::Result<(String, StageOutcome, i64)> {
    decline_reason_on(filter_cfg, BODY).await
}

#[tokio::test]
async fn a_rule_that_fires_on_an_unspliceable_body_records_filter_unspliceable()
-> anyhow::Result<()> {
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(12, "drop-me", None)],
    };
    let body: &'static [u8] = br#"{"model":"m","model":"m","system":[{"type":"text","text":"keep"},{"type":"text","text":"<drop-me>x</drop-me>"}]}"#;
    let (reason, outcome, _) = decline_reason_on(filter_cfg, body).await?;
    assert_eq!(reason, "filter_unspliceable");
    assert_eq!(outcome, StageOutcome::Unchanged);
    Ok(())
}

async fn decline_reason_on(
    filter_cfg: FilterConfig,
    raw: &'static [u8],
) -> anyhow::Result<(String, StageOutcome, i64)> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let session_toggles = state.resolve_session_toggles("session-filter-decline-test");
    let lesson_snapshot = LessonSnapshot::default();
    let turn_origin = TurnOrigin::PrimaryFirst;
    let ctx = StageContext {
        state: &state,
        session_toggles: &session_toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id: "session-filter-decline-test",
        cwd: "",
        project_id: None,
        turn_origin: &turn_origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    let mut body = StageBody::new(Bytes::from_static(raw), "orig".to_string());
    FilterStage.apply(&ctx, &mut body).await;
    assert!(!body.filter_applied());
    assert_eq!(body.body().as_ref(), raw);
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    anyhow::ensure!(
        manifest.stages.len() == 1,
        "a declining filter stage must record exactly one entry: {:?}",
        manifest.stages
    );
    let entry = &manifest.stages[0];
    anyhow::ensure!(entry.stage == "filter", "stage was {}", entry.stage);
    anyhow::ensure!(
        manifest.verify_chain().is_ok(),
        "the manifest hash chain must stay closed"
    );
    let rule_count = entry.resolved_parameters["rule_count"]
        .as_i64()
        .ok_or_else(|| anyhow::anyhow!("rule_count missing"))?;
    Ok((entry.reason_code.clone(), entry.outcome, rule_count))
}

#[tokio::test]
async fn an_empty_ruleset_records_filter_no_rules() -> anyhow::Result<()> {
    let (reason, outcome, rule_count) = decline_reason(FilterConfig::default()).await?;
    assert_eq!(reason, "filter_no_rules");
    assert_eq!(outcome, StageOutcome::Unchanged);
    assert_eq!(rule_count, 0);
    Ok(())
}

#[tokio::test]
async fn rules_that_match_nothing_record_filter_no_match() -> anyhow::Result<()> {
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(11, "absent-tag", None)],
    };
    let (reason, outcome, rule_count) = decline_reason(filter_cfg).await?;
    assert_eq!(reason, "filter_no_match");
    assert_eq!(outcome, StageOutcome::Unchanged);
    assert_eq!(rule_count, 1);
    Ok(())
}

#[tokio::test]
async fn rules_scoped_to_another_project_record_no_applicable_rules() -> anyhow::Result<()> {
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(12, "hello", Some(i64::MAX))],
    };
    let (reason, outcome, _rule_count) = decline_reason(filter_cfg).await?;
    assert_eq!(reason, "filter_no_applicable_rules");
    assert_eq!(outcome, StageOutcome::Unchanged);
    Ok(())
}

#[tokio::test]
async fn a_later_request_of_a_session_never_rewritten_is_left_alone_and_asked_once()
-> anyhow::Result<()> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let session_toggles = state.resolve_session_toggles("session-filter-recover-test");
    let lesson_snapshot = LessonSnapshot::default();
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(1, "nomatch", None)],
    };
    let turn_origin = TurnOrigin::Primary;
    let ctx = StageContext {
        state: &state,
        session_toggles: &session_toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id: "session-filter-recover-test",
        cwd: "",
        project_id: None,
        turn_origin: &turn_origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    anyhow::ensure!(
        FilterStage.enabled(&ctx),
        "a session mike has not seen since it started is asked about once"
    );
    let mut body = StageBody::new(Bytes::from_static(BODY), "orig".to_string());
    FilterStage.apply(&ctx, &mut body).await;
    assert_eq!(body.body().as_ref(), BODY);
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    assert_eq!(manifest.stages[0].reason_code, "filter_not_in_force");
    anyhow::ensure!(
        !FilterStage.enabled(&ctx),
        "once known to be unfiltered the session is not asked about again"
    );
    Ok(())
}

#[tokio::test]
async fn continuation_after_restart_leaves_the_session_undecided() -> anyhow::Result<()> {
    const CONTINUATION: &[u8] = br#"{"thread":{"type":"continue"},"system":[{"type":"text","text":"x-anthropic-billing-header: cch=1"}],"messages":[]}"#;
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let session_toggles = state.resolve_session_toggles("session-continuation-restart");
    let lesson_snapshot = LessonSnapshot::default();
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(1, "nomatch", None)],
    };
    let turn_origin = TurnOrigin::Primary;
    let ctx = StageContext {
        state: &state,
        session_toggles: &session_toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id: "session-continuation-restart",
        cwd: "",
        project_id: None,
        turn_origin: &turn_origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    let mut body = StageBody::new(Bytes::from_static(CONTINUATION), "orig".to_string());
    FilterStage.apply(&ctx, &mut body).await;
    assert_eq!(body.body().as_ref(), CONTINUATION);
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    assert_eq!(
        manifest.stages[0].reason_code,
        "filter_continuation_without_system"
    );
    anyhow::ensure!(
        FilterStage.enabled(&ctx),
        "the next full re-send must still be asked about"
    );
    Ok(())
}

#[tokio::test]
async fn recovery_of_a_previously_filtered_session_records_unspliceable() -> anyhow::Result<()> {
    let state =
        crate::state::AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let id = "session-filter-unspliceable-recovery";
    let toggles = state.resolve_session_toggles(id);
    let filter_cfg = FilterConfig {
        rules: vec![drop_rule(12, "drop-me", None)],
    };
    let lessons = LessonSnapshot::default();
    let origin = TurnOrigin::Primary;
    let ctx = StageContext {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lessons,
        session_id: id,
        cwd: "",
        project_id: None,
        turn_origin: &origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    let raw = br#"{"model":"m","model":"m","system":[{"type":"text","text":"keep"},{"type":"text","text":"<drop-me>x</drop-me>"}]}"#;
    assert!(!state.system_replay.has(id));
    let mut body = StageBody::new(Bytes::from_static(raw), "orig".to_owned());
    FilterStage.recover_filtered(&ctx, &mut body);
    assert!(!body.filter_applied());
    assert_eq!(body.body().as_ref(), raw);
    let manifest = body.into_parts().manifest.finish("orig".to_owned());
    assert_eq!(manifest.stages.len(), 1);
    let entry = &manifest.stages[0];
    assert_eq!(entry.reason_code, "filter_unspliceable");
    assert_eq!(entry.outcome, StageOutcome::Unchanged);
    assert_eq!(
        entry.resolved_parameters["firing_rule_ids"],
        serde_json::json!([12])
    );
    assert!(manifest.verify_chain().is_ok());
    assert!(!FilterStage.enabled(&ctx));
    Ok(())
}
