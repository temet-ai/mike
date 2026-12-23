use bytes::Bytes;

use super::stage::ReadDedupStage;
use crate::extract::request::TurnOrigin;
use crate::feature_toggles::ResolvedToggles;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody, StageContext};
use crate::store::models::RequestId;
use crate::wire::splice::assert_changed_only_within;

const READ_T1: &str = r#"{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"/tmp/a.rs"}}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"fn main() {}","cache_control":{"type":"ephemeral"}}]}"#;
const READ_T2: &str = r#"{"role":"assistant","content":[{"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"/tmp/a.rs"}}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"fn main() {}"}]}"#;
const THINKING_READ_T2: &str = r#"{"role":"assistant","content":[{"type":"thinking","thinking":"t","signature":"s"},{"type":"tool_use","id":"t2","name":"Read","input":{"file_path":"/tmp/a.rs"}}]},{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","content":"fn main() {}"}]}"#;

fn body(root_prefix: &str, messages: &[&str]) -> Vec<u8> {
    format!(
        r#"{{"model":"claude-opus-4",{root_prefix}"messages":[{}],"system":[{{"type":"text","text":"sys"}}],"tools":[],"stream":true}}"#,
        messages.join(",")
    )
    .into_bytes()
}

async fn run(session_id: &str, second: Vec<u8>) -> anyhow::Result<StageBody> {
    run_with_reply(
        session_id,
        second,
        crate::conversation::ContinuedReply::none(),
    )
    .await
}

async fn run_with_reply(
    session_id: &str,
    second: Vec<u8>,
    reply: crate::conversation::ContinuedReply,
) -> anyhow::Result<StageBody> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let mut toggles: ResolvedToggles = (*state.resolve_session_toggles(session_id)).clone();
    toggles
        .features
        .update::<crate::features_settings::ContextShapingOverlay>(|o| {
            o.compression_dedup_enabled = true;
        });
    let filter_cfg = FilterConfig::default();
    let lesson_snapshot = LessonSnapshot::default();
    let turn_origin = TurnOrigin::Primary;
    let ctx = StageContext {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lesson_snapshot,
        session_id,
        cwd: "",
        project_id: None,
        turn_origin: &turn_origin,
        request_id: RequestId::next(),
        is_tool_loop: false,
        subagent_persona: None,
        has_agent_id: false,
    };
    let first = body("", &[READ_T1]);
    ReadDedupStage
        .apply(&ctx, &mut StageBody::new(Bytes::from(first), "orig".into()))
        .await;
    let mut out = StageBody::new(Bytes::from(second), "orig".into()).with_reply(reply);
    ReadDedupStage.apply(&ctx, &mut out).await;
    Ok(out)
}

fn reason(body: StageBody) -> String {
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    manifest
        .stages
        .first()
        .map(|stage| stage.reason_code.clone())
        .unwrap_or_default()
}

#[tokio::test]
async fn read_dedup_keeps_bytes_outside_span() -> anyhow::Result<()> {
    let second = body("", &[READ_T1, READ_T2]);
    let out = run("read-dedup-splice-span", second.clone()).await?;
    assert!(out.filter_applied(), "{}", reason(out));
    assert_changed_only_within(&second, out.body(), &["/messages/3/content/0/content"]);
    Ok(())
}

#[tokio::test]
async fn read_dedup_continued_thinking_stands_aside() -> anyhow::Result<()> {
    let messages: serde_json::Value = serde_json::from_str(&format!("[{THINKING_READ_T2}]"))?;
    let reply = crate::conversation::ContinuedReply::from_value(&messages[0]);
    let user = serde_json::to_string(&messages[1])?;
    let second = body(
        r#""thread":{"type":"continue","previous_message_id":"msg_2"},"#,
        &[&user],
    );
    let out = run_with_reply("read-dedup-splice-thinking", second.clone(), reply).await?;
    assert!(!out.filter_applied());
    assert_eq!(out.body().as_ref(), second.as_slice());
    assert_eq!(reason(out), "read_dedup_before_thinking");
    Ok(())
}

#[tokio::test]
async fn read_dedup_after_earlier_thinking_keeps_the_prefix() -> anyhow::Result<()> {
    let second = body("", &[READ_T1, THINKING_READ_T2]);
    let out = run("read-dedup-splice-after-thinking", second.clone()).await?;
    assert!(out.filter_applied(), "{}", reason(out));
    assert_changed_only_within(&second, out.body(), &["/messages/3/content/0/content"]);
    Ok(())
}

#[tokio::test]
async fn read_dedup_unspliceable_body_is_left_unchanged() -> anyhow::Result<()> {
    let second = body(r#""model":"claude-opus-4","#, &[READ_T1, READ_T2]);
    let out = run("read-dedup-splice-duplicate", second.clone()).await?;
    assert!(!out.filter_applied());
    assert_eq!(out.body().as_ref(), second.as_slice());
    assert_eq!(reason(out), "read_dedup_unspliceable");
    Ok(())
}
