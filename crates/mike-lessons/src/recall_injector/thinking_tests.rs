use std::sync::Arc;

use serde_json::{Value, json};

use super::{RecallInjectionRequest, RecallInjectorConfig, RecallOutcome, apply_recall_injection};
use crate::lesson_cache::LessonSnapshot;
use crate::proxy::remote_control::ReplyStreams;
use crate::proxy::remote_control::inject::PushDeps;
use crate::store::models::RequestId;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;

const RULE: &str = "tag the release before the deploy";

fn push_deps() -> PushDeps {
    PushDeps {
        persist: None,
        remote_control_streams: ReplyStreams::default(),
        gate: Arc::new(crate::injection::InjectionGate),
        store: Arc::new(tokio::sync::RwLock::new(crate::store::RequestStore::new(
            crate::store::retention::RetentionPolicy::default(),
        ))),
    }
}

async fn project_with_a_deploy_lesson(f: &Fixture) -> anyhow::Result<i64> {
    let project_id: i64 = sqlx::query_scalar("SELECT project_id FROM memory.lessons WHERE id = $1")
        .bind(f.lessons[0])
        .fetch_one(f.handle.pool())
        .await?;
    f.handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id,
            kind: "convention",
            text: RULE,
            topic: Some("deploy"),
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    Ok(project_id)
}

#[tokio::test]
async fn recall_after_a_reply_with_thinking_injects_the_topic_lessons() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let project_id = project_with_a_deploy_lesson(&f).await?;
    let sent = json!({"messages": [
        {"role": "user", "content": "check the release"},
        {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "the deploy rules", "signature": "sig"},
            {"type": "text", "text": "Checked. <mem:recall topic=\"deploy\"/><mem:recall topic=\"none\"/>"}
        ]},
        {"role": "user", "content": [{"type": "text", "text": "go on"}]}
    ]});
    let outcome = apply_recall_injection(RecallInjectionRequest {
        raw: &serde_json::to_vec(&sent)?,
        project_id: Some(project_id),
        persist: &Some(f.handle.clone()),
        snapshot: &LessonSnapshot::default(),
        cfg: &RecallInjectorConfig {
            enabled: true,
            max_lessons_per_topic: 5,
        },
        request_id: RequestId::next(),
        session_id: &f.session.to_string(),
        push_deps: &push_deps(),
    })
    .await;
    let RecallOutcome::Injected {
        new_body, topics, ..
    } = outcome
    else {
        anyhow::bail!("recall declined: {outcome:?}");
    };
    assert_eq!(topics, ["deploy"], "only the topics that came are named");
    let given: Value = serde_json::from_slice(&new_body)?;
    assert_eq!(
        given["messages"][1], sent["messages"][1],
        "the reply and its signed thinking stay as they were"
    );
    let newest = given["messages"][2].to_string();
    assert!(
        newest.contains(RULE) && newest.contains("proxy-recall"),
        "{newest}"
    );
    Ok(())
}
