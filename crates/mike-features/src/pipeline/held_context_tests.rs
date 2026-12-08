use bytes::Bytes;
use serde_json::{Value, json};

use super::*;
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::LessonSnapshot;
use crate::reminders::stage_test_support::{StageCtxFixture, make_ctx};
use crate::state::AppState;

const SUMMARY: &str = "This session is being continued from a previous conversation that ran out of context. Summary A.";

fn body(thread: Option<&str>, text: &str) -> Bytes {
    let mut value = json!({"messages": [
        {"role": "user", "content": [{"type": "text", "text": text}]}
    ]});
    if let Some(kind) = thread {
        value["thread"] = json!({"type": kind});
    }
    Bytes::from(Value::to_string(&value))
}

async fn bind_each(session_id: &str, bodies: &[Bytes]) -> anyhow::Result<Vec<BindOutcome>> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let resolved = state.resolve_session_toggles(session_id);
    let (filter_cfg, snapshot) = (FilterConfig::default(), LessonSnapshot::default());
    let origin = TurnOrigin::Primary;
    let ctx = make_ctx(StageCtxFixture {
        state: &state,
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
    let mut outcomes = Vec::new();
    for (index, sent) in bodies.iter().enumerate() {
        let mut stage_body = StageBody::new(sent.clone(), "orig".to_string());
        let Some(pending) = observe(&ctx, &mut stage_body) else {
            anyhow::bail!("the main lane is observed");
        };
        let captured = RequestId::from_raw(910_000 + index as u64);
        outcomes.push(pending.bind(&state, captured));
    }
    Ok(outcomes)
}

fn starts(outcomes: &[BindOutcome]) -> Vec<bool> {
    outcomes.iter().map(|o| o.starts_context).collect()
}

#[tokio::test]
async fn whole_resend_starts_no_context() -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let outcomes = bind_each(&session, &[body(None, "hi"), body(None, "hi")]).await?;
    assert_eq!(starts(&outcomes), [false, false]);
    assert!(outcomes.iter().all(|o| !o.continues));
    Ok(())
}

#[tokio::test]
async fn recreate_starts_no_context() -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let outcomes = bind_each(
        &session,
        &[body(Some("create"), "hi"), body(Some("create"), "hi")],
    )
    .await?;
    assert_eq!(starts(&outcomes), [false, false]);
    Ok(())
}

#[tokio::test]
async fn compacted_body_starts_one_context() -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let bodies = [
        body(Some("create"), SUMMARY),
        body(Some("continue"), "next"),
        body(None, SUMMARY),
    ];
    let outcomes = bind_each(&session, &bodies).await?;
    assert_eq!(starts(&outcomes), [true, false, false]);
    assert!(outcomes[1].continues);
    Ok(())
}

#[tokio::test]
async fn bind_reports_starts_context_only_for_new_summary() -> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let second = SUMMARY.replace("Summary A.", "Summary B.");
    let bodies = [
        body(Some("create"), SUMMARY),
        body(Some("create"), SUMMARY),
        body(Some("create"), &second),
    ];
    let outcomes = bind_each(&session, &bodies).await?;
    assert_eq!(starts(&outcomes), [true, false, true]);
    Ok(())
}
