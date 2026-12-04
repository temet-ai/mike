use bytes::Bytes;
use serde_json::json;

use super::Lessons;
use crate::conversation::{ContinuedReply, EarlierTurns};
use crate::extract::request::TurnOrigin;
use crate::feature_toggles::ResolvedToggles;
use crate::filter::FilterConfig;
use crate::lesson_worker::LessonSnapshot;
use crate::pipeline::{self, RequestStage, StageBody};
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};

#[test]
fn registry_stages_needing_the_rebuilt_turns_are_only_the_held_block_readers() {
    let waiting: Vec<&str> = pipeline::registry(&Lessons)
        .iter()
        .filter(|stage| stage.needs_whole_history())
        .map(|stage| stage.name())
        .collect();
    assert_eq!(
        waiting,
        vec!["memory_keeper", "self_identity", "workspace_briefing"]
    );
}

#[tokio::test]
async fn run_continuation_without_rebuilt_turns_runs_recall_and_reminders_on_the_reply()
-> anyhow::Result<()> {
    let state =
        crate::state::AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let session = uuid::Uuid::new_v4().to_string();
    let mut toggles: ResolvedToggles = (*state.resolve_session_toggles(&session)).clone();
    toggles.recall_injector = true;
    toggles.reminders = true;
    let filter_cfg = FilterConfig::default();
    let lessons = LessonSnapshot::default();
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: &lessons,
        turn_origin: &origin,
        session_id: &session,
        project_path: "/test/project",
        is_tool_loop: false,
        subagent_persona: None,
    });
    let continuation = serde_json::to_vec(&json!({
        "thread": {"type": "continue", "previous_message_id": "msg_1"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": "go on"}]}],
    }))?;
    let reply =
        ContinuedReply::from_value(&json!({"id": "msg_1", "role": "assistant", "content": [
            {"type": "text", "text": "checking <mem:recall topic=\"deploy\"/>"}
        ]}));
    let mut body = StageBody::new(Bytes::from(continuation), "orig".to_owned())
        .with_earlier(EarlierTurns::unavailable())
        .with_reply(reply);
    let stages: Vec<Box<dyn RequestStage>> = vec![
        Box::new(crate::recall_injector::stage::RecallInjectorStage),
        Box::new(crate::reminders::stage::RemindersStage),
    ];

    pipeline::run(&stages, &ctx, &mut body).await;

    let manifest = body.into_parts().manifest.finish("orig".to_owned());
    let reasons: Vec<(&str, &str)> = manifest
        .stages
        .iter()
        .map(|s| (s.stage.as_ref(), s.reason_code.as_ref()))
        .collect();
    assert!(
        reasons
            .iter()
            .all(|(_, reason)| *reason != pipeline::HISTORY_UNKNOWN),
        "{reasons:?}"
    );
    assert!(
        reasons.contains(&("recall_injector", "recall_no_persist")),
        "{reasons:?}"
    );
    assert!(
        reasons.iter().any(|(stage, _)| *stage == "reminders"),
        "{reasons:?}"
    );
    Ok(())
}
