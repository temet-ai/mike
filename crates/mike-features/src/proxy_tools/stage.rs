use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::proxy_tools::declare::{self, DeclareOutcome};
use crate::proxy_tools::session::{Holder, holder};
use crate::wire::manifest::AppliedStage;

pub struct ProxyToolsStage;

const CLIENT_SERVES: &str = "client_serves_proxy_tools";

#[async_trait::async_trait]
impl RequestStage for ProxyToolsStage {
    fn name(&self) -> &'static str {
        "proxy_tools"
    }

    fn enabled(&self, ctx: &StageContext<'_>) -> bool {
        ctx.session_toggles.proxy_tools
    }

    async fn apply(&self, ctx: &StageContext<'_>, body: &mut StageBody) {
        if !ctx.turn_origin.resends_the_session_tool_list() {
            body.decline(
                "proxy_tools",
                "proxy_tools_sidecar_call",
                serde_json::json!({ "turn_origin": ctx.turn_origin.to_string() }),
            );
            return;
        }
        let client_serves = crate::state::client_serves(ctx.state, CLIENT_SERVES);
        let declined_for = match holder(body.body(), client_serves) {
            Holder::Client => Some("proxy_tools_served_by_client"),
            Holder::McpServer => Some("proxy_tools_session_has_them"),
            Holder::Nobody => None,
        };
        if let Some(reason) = declined_for {
            body.decline("proxy_tools", reason, serde_json::json!({}));
            return;
        }
        let DeclareOutcome::Declared { new_body, declared } = declare::declare_tools(body.body())
        else {
            body.decline(
                "proxy_tools",
                "proxy_tools_nothing_declared",
                serde_json::json!({}),
            );
            return;
        };

        tracing::info!(
            request_id = %ctx.request_id,
            session_id = %ctx.session_id,
            declared = ?declared,
            "proxy declared its own tools into the request"
        );
        body.rewrite(
            new_body.clone(),
            AppliedStage {
                stage: "proxy_tools",
                policy_id: "proxy_tools",
                policy_version: 1,
                resolved_parameters: serde_json::json!({ "declared": declared }),
                new_bytes: new_body.as_ref(),
                targets: Vec::new(),
                reason_code: "proxy_tool_declaration",
                detail: Some(format!("declared {}", declared.join(", "))),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use serde_json::Value;

    use super::*;
    use crate::extract::request::TurnOrigin;
    use crate::filter::FilterConfig;
    use crate::lesson_cache::LessonSnapshot;
    use crate::store::models::RequestId;

    const BODY: &[u8] =
        br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"system":"S","tools":[{"name":"Read"}]}"#;

    fn make_ctx<'a>(
        state: &'a crate::state::AppState,
        session_toggles: &'a crate::feature_toggles::ResolvedToggles,
        filter_cfg: &'a FilterConfig,
        lesson_snapshot: &'a LessonSnapshot,
        turn_origin: &'a TurnOrigin,
    ) -> StageContext<'a> {
        StageContext {
            state,
            session_toggles,
            filter_cfg,
            lesson_snapshot,
            session_id: "s",
            project_path: "/repo",
            turn_origin,
            request_id: RequestId::next(),
            is_tool_loop: false,
            subagent_persona: None,
            has_agent_id: false,
        }
    }

    #[tokio::test]
    async fn declares_the_catalogue_and_records_a_manifest_entry() -> anyhow::Result<()> {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = crate::state::AppState::new(config).await?;
        let mut session_toggles =
            (*state.resolve_session_toggles("session-proxy-tools-stage-test")).clone();
        session_toggles.proxy_tools = true;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let turn_origin = TurnOrigin::Primary;
        let ctx = make_ctx(
            &state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );

        let mut body = StageBody::new(Bytes::from_static(BODY), "orig".to_string());
        assert!(ProxyToolsStage.enabled(&ctx));
        ProxyToolsStage.apply(&ctx, &mut body).await;

        assert!(body.filter_applied(), "the stage must record its rewrite");
        let v: Value = serde_json::from_slice(body.body())?;
        let names: Vec<&str> = v["tools"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("tools must be an array"))?
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(
            names,
            vec!["Read", crate::proxy_tools::roster::TOOL_NAME],
            "the client's tools must come first and keep their bytes"
        );

        let parts = body.into_parts();
        let manifest = parts.manifest.finish("orig".to_string());
        assert_eq!(manifest.stages.len(), 1);
        assert_eq!(
            manifest.stages[0].stage, "proxy_tools",
            "capture must be able to see that the proxy declared a tool"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_body_with_nothing_to_declare_records_a_decline() -> anyhow::Result<()> {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = crate::state::AppState::new(config).await?;
        let mut session_toggles =
            (*state.resolve_session_toggles("session-proxy-tools-stage-test")).clone();
        session_toggles.proxy_tools = true;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let turn_origin = TurnOrigin::Primary;
        let ctx = make_ctx(
            &state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );

        let mut body = StageBody::new(Bytes::from_static(b"not json"), "orig".to_string());
        ProxyToolsStage.apply(&ctx, &mut body).await;

        assert!(!body.filter_applied());
        let manifest = body.into_parts().manifest.finish("orig".to_string());
        assert_eq!(manifest.stages.len(), 1);
        assert_eq!(manifest.stages[0].stage, "proxy_tools");
        assert_eq!(
            manifest.stages[0].reason_code,
            "proxy_tools_nothing_declared"
        );
        assert_eq!(manifest.verify_chain(), Ok(()));
        Ok(())
    }

    async fn decline_reason(
        raw: &'static [u8],
        turn_origin: TurnOrigin,
    ) -> anyhow::Result<(bool, String)> {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = crate::state::AppState::new(config).await?;
        let mut session_toggles =
            (*state.resolve_session_toggles("session-proxy-tools-stage-test")).clone();
        session_toggles.proxy_tools = true;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let ctx = make_ctx(
            &state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );

        let mut body = StageBody::new(Bytes::from_static(raw), "orig".to_string());
        ProxyToolsStage.apply(&ctx, &mut body).await;

        let changed = body.filter_applied();
        let manifest = body.into_parts().manifest.finish("orig".to_string());
        assert_eq!(manifest.stages.len(), 1);
        Ok((changed, manifest.stages[0].reason_code.clone()))
    }

    #[tokio::test]
    async fn apply_mcp_tool_loaded_on_demand_keeps_the_declaration() -> anyhow::Result<()> {
        let loaded: &'static [u8] = br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"system":"S","tools":[{"name":"Read"},{"name":"mcp__mike__get_workspace_roster","defer_loading":true}]}"#;
        let (first, _) = decline_reason(BODY, TurnOrigin::Primary).await?;
        let (later, reason) = decline_reason(loaded, TurnOrigin::Primary).await?;
        anyhow::ensure!(first, "mike declares on the first request");
        anyhow::ensure!(
            later,
            "a tool the session loads on demand must not change the tools mike sends: {reason}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn a_session_that_brought_mikes_tools_itself_is_left_alone() -> anyhow::Result<()> {
        let raw = br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"tools":[{"name":"Read"},{"name":"mcp__mike__get_workspace_roster"}]}"#;
        let (changed, reason) = decline_reason(raw, TurnOrigin::Primary).await?;
        assert!(
            !changed,
            "the session already has the roster as its own tool"
        );
        assert_eq!(reason, "proxy_tools_session_has_them");
        Ok(())
    }

    #[tokio::test]
    async fn a_sidecar_call_that_shares_nothing_with_the_session_is_left_alone()
    -> anyhow::Result<()> {
        for origin in [
            TurnOrigin::TitleSidecar,
            TurnOrigin::WebFetchSidecar,
            TurnOrigin::MonitorSidecar,
            TurnOrigin::QuotaProbe,
            TurnOrigin::AdvisorSidecar,
        ] {
            let (changed, reason) = decline_reason(BODY, origin).await?;
            assert!(!changed);
            assert_eq!(reason, "proxy_tools_sidecar_call");
        }
        Ok(())
    }

    #[tokio::test]
    async fn the_next_prompt_suggestion_keeps_the_tool_list_its_session_sends() -> anyhow::Result<()>
    {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = crate::state::AppState::new(config).await?;
        let mut session_toggles =
            (*state.resolve_session_toggles("session-proxy-tools-stage-test")).clone();
        session_toggles.proxy_tools = true;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let turn_origin = TurnOrigin::NextInputSuggestionSidecar;
        let ctx = make_ctx(
            &state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );

        let mut body = StageBody::new(Bytes::from_static(BODY), "orig".to_string());
        ProxyToolsStage.apply(&ctx, &mut body).await;

        assert!(
            body.filter_applied(),
            "a different tool list from the main request would miss its prompt cache"
        );
        Ok(())
    }

    async fn decision_with_client_serving(
        state: &crate::state::AppState,
        session_id: &str,
        raw: &'static [u8],
    ) -> anyhow::Result<(bool, String)> {
        let mut session_toggles = (*state.resolve_session_toggles(session_id)).clone();
        session_toggles.proxy_tools = true;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let turn_origin = TurnOrigin::Primary;
        let mut ctx = make_ctx(
            state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );
        ctx.session_id = session_id;
        let mut body = StageBody::new(Bytes::from_static(raw), "orig".to_string());
        ProxyToolsStage.apply(&ctx, &mut body).await;
        let changed = body.filter_applied();
        let manifest = body.into_parts().manifest.finish("orig".to_string());
        Ok((changed, manifest.stages[0].reason_code.clone()))
    }

    const WITH_CLIENT_COPY: &[u8] = br#"{"model":"m","messages":[{"role":"user","content":"hi"}],"system":"S","tools":[{"name":"Read"},{"name":"mcp__tether__mike_session_roster"}]}"#;
    const WITH_CLIENT_COPY_AND_A_LOADED_TOOL: &[u8] = br#"{"model":"m","messages":[{"role":"user","content":"ok"}],"system":"S","thread":{"type":"continue","previous_message_id":"msg_1"},"tools":[{"name":"Read"},{"name":"mcp__mike__send_session_message","defer_loading":true},{"name":"mcp__tether__mike_session_roster"}]}"#;

    #[tokio::test]
    async fn apply_client_copy_in_the_tools_declines_on_every_request() -> anyhow::Result<()> {
        let state = crate::state::AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
        crate::state::serve_every_stage_for_tests(&state);
        let session = "11111111-1111-4111-8111-111111111111";
        for raw in [WITH_CLIENT_COPY, WITH_CLIENT_COPY_AND_A_LOADED_TOOL] {
            let (changed, reason) = decision_with_client_serving(&state, session, raw).await?;
            assert!(!changed, "the client's copy serves the roster");
            assert_eq!(reason, "proxy_tools_served_by_client");
        }
        Ok(())
    }

    #[tokio::test]
    async fn apply_client_fetching_the_declared_tools_mid_session_keeps_the_tools_block()
    -> anyhow::Result<()> {
        let state = crate::state::AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
        crate::state::serve_every_stage_for_tests(&state);
        let session = "22222222-2222-4222-8222-222222222222";
        let (before, _) = decision_with_client_serving(&state, session, BODY).await?;
        let fetched = crate::api::session_proxy_tools::get_proxy_tools(
            axum::extract::State(state.clone()),
            axum::extract::Path(session.to_owned()),
        )
        .await;
        anyhow::ensure!(fetched.is_ok(), "the client's fetch must be answered");
        let (after, reason) = decision_with_client_serving(&state, session, BODY).await?;
        anyhow::ensure!(before, "mike declares for a session whose tools lack a copy");
        anyhow::ensure!(
            after,
            "a fetch mid-session must not drop a tool the thread already holds: {reason}"
        );
        Ok(())
    }

    #[tokio::test]
    async fn apply_client_copy_with_the_toggle_off_is_declared() -> anyhow::Result<()> {
        let (changed, reason) = decline_reason(WITH_CLIENT_COPY, TurnOrigin::Primary).await?;
        assert!(changed, "with client serving off, mike answers the roster: {reason}");
        Ok(())
    }

    #[tokio::test]
    async fn a_disabled_toggle_leaves_the_body_alone() -> anyhow::Result<()> {
        let config = crate::config::ProxyConfig::for_tests_in_memory();
        let state = crate::state::AppState::new(config).await?;
        let mut session_toggles =
            (*state.resolve_session_toggles("session-proxy-tools-stage-test")).clone();
        session_toggles.proxy_tools = false;
        let filter_cfg = FilterConfig::default();
        let lesson_snapshot = LessonSnapshot::default();
        let turn_origin = TurnOrigin::Primary;
        let ctx = make_ctx(
            &state,
            &session_toggles,
            &filter_cfg,
            &lesson_snapshot,
            &turn_origin,
        );
        assert!(
            !ProxyToolsStage.enabled(&ctx),
            "with the toggle off the stage must not run at all"
        );
        Ok(())
    }
}
