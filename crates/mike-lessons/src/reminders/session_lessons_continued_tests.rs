use bytes::Bytes;
use serde_json::json;

use super::session_lessons_stage::SessionLessonsStage;
use super::stage_test_support::{StageCtxFixture, make_ctx};
use super::test_support::sample_request;
use crate::extract::request::TurnOrigin;
use crate::feature_toggles::ResolvedToggles;
use crate::filter::FilterConfig;
use crate::lesson_worker::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody};
use crate::store::models::RequestId;

const SESSION: &str = "session-lessons-continued-tool-step-test";
const EARLIER_PROMPT: &str = "use make targets";
const LESSON: &str = "always use make targets";
const DATABASE_ID: u64 = 700_000;

#[tokio::test]
async fn session_lessons_continued_tool_step_matches_the_turns_prompt() -> anyhow::Result<()> {
    let config = crate::config::ProxyConfig::for_tests_in_memory();
    let state = crate::state::AppState::new(config).await?;
    let mut earlier = sample_request(RequestId::from_raw(DATABASE_ID), SESSION);
    earlier.human_prompt = EARLIER_PROMPT.to_owned();
    state.store.write().await.hold_prompt(&earlier);
    let mut toggles: ResolvedToggles = (*state.resolve_session_toggles(SESSION)).clone();
    toggles
        .features
        .update::<crate::features_settings::RemindersOverlay>(|o| o.inject_lessons = true);
    let snapshot =
        LessonSnapshot::from_pairs([(1, vec![("correction".to_owned(), LESSON.to_owned())])]);
    let (key, _) = snapshot
        .relevance
        .query_to_embed(EARLIER_PROMPT)
        .await
        .ok_or_else(|| anyhow::anyhow!("the prompt has no key"))?;
    snapshot.relevance.cache_query("", "", key, vec![1.0]).await;
    let filter_cfg = FilterConfig::default();
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &snapshot,
        turn_origin: &TurnOrigin::Primary,
        session_id: SESSION,
        cwd: "my-project",
        project_id: Some(1),
        is_tool_loop: true,
        subagent_persona: None,
    });
    let tool_step = json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}
        ]}],
    });

    let mut body = StageBody::new(
        Bytes::from(serde_json::to_vec(&tool_step)?),
        "orig".to_owned(),
    );
    SessionLessonsStage.apply(&ctx, &mut body).await;

    assert!(
        String::from_utf8_lossy(body.body()).contains(LESSON),
        "{:?}",
        body.body()
    );
    Ok(())
}
