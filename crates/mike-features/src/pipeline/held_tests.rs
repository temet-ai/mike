use bytes::Bytes;
use serde_json::json;

use super::*;
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};
use crate::state::AppState;

const IDENTITY: &str =
    "<system-reminder source=\"proxy-self-identity\">\nsession_id is: abc\n</system-reminder>";

fn create(text: &str) -> Bytes {
    Bytes::from(
        json!({"thread": {"type": "create"}, "messages": [
            {"role": "user", "content": [{"type": "text", "text": text}]}
        ]})
        .to_string(),
    )
}

async fn observed(origin: TurnOrigin, original: Bytes, sent: Bytes) -> anyhow::Result<Vec<String>> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session_id = uuid::Uuid::new_v4().to_string();
    let resolved = state.resolve_session_toggles(&session_id);
    let (filter_cfg, snapshot) = (FilterConfig::default(), LessonSnapshot::default());
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &resolved,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &origin,
        session_id: &session_id,
        cwd: "proj",
        project_id: None,
        is_tool_loop: false,
        subagent_persona: None,
    });
    let mut body = StageBody::new(original, "orig".to_string());
    body.absorb(sent);
    observe(&ctx, &mut body);
    let manifest = body.into_parts().manifest.finish("orig".to_string());
    Ok(manifest
        .stages
        .iter()
        .filter(|stage| stage.stage == STAGE)
        .map(|stage| stage.reason_code.to_string())
        .collect())
}

#[tokio::test]
async fn observe_proxy_copy_of_a_block_the_client_placed_is_a_repeat_in_the_manifest()
-> anyhow::Result<()> {
    let original = create(&format!("hi\n{IDENTITY}"));
    let sent = create(&format!("hi\n{IDENTITY}\n{IDENTITY}"));
    let codes = observed(TurnOrigin::PrimaryFirst, original, sent).await?;
    assert_eq!(codes, [REPEAT]);
    Ok(())
}

#[tokio::test]
async fn observe_one_copy_records_nothing_in_the_manifest() -> anyhow::Result<()> {
    let sent = create(&format!("hi\n{IDENTITY}"));
    let codes = observed(TurnOrigin::PrimaryFirst, create("hi"), sent).await?;
    assert!(codes.is_empty());
    Ok(())
}

#[tokio::test]
async fn observe_side_lane_request_is_not_read() -> anyhow::Result<()> {
    let sent = create(&format!("hi\n{IDENTITY}\n{IDENTITY}"));
    let codes = observed(TurnOrigin::TitleSidecar, sent.clone(), sent).await?;
    assert!(codes.is_empty());
    Ok(())
}
