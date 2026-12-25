use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use wiremock::MockServer;

use super::session_lessons::{SessionLessonsRequest, apply_session_lessons_with_floor};
use super::session_lessons_query::conversation_ask;
use super::supply_floor::POINT;
use super::supply_floor::rows_tests::{
    asked_bodies, ready_session, reply_with_situations, stub, wait_background,
};
use super::test_support::noop_push_deps;
use super::{RemindersConfig, RemindersOutcome};
use crate::extract::request::TurnOrigin;
use crate::lesson_cache::SessionAudience;
use crate::lesson_worker::LessonSnapshot;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::settings::SettingsOverlay;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const PLAIN: i64 = 1;
const SITUATIONAL: i64 = 2;

struct World {
    _db: TestDbHandle,
    persist: PersistHandle,
    session: String,
    snapshot: LessonSnapshot,
    asked: AtomicU32,
}

impl World {
    async fn new() -> anyhow::Result<Self> {
        let db = TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?
            .acquire()
            .await?;
        let persist = db.persist().await?;
        let session = ready_session(&persist).await?;
        let lesson = |text: &str| ("correction".to_owned(), text.to_owned());
        let mut snapshot = LessonSnapshot::from_pairs([(
            1,
            vec![
                lesson("Check the packaged binary of the release build twice"),
                lesson("On a release build, check the packaged binary"),
            ],
        )]);
        for lesson in snapshot.by_project.values_mut().flatten() {
            lesson.situational = lesson.id == SITUATIONAL;
        }
        Ok(Self {
            _db: db,
            persist,
            session,
            snapshot,
            asked: AtomicU32::new(0),
        })
    }

    fn decider(&self, server: &MockServer, mode: DecisionMode) -> anyhow::Result<Decider> {
        let client = OpenRouterClient::new(
            "sk-test".to_owned(),
            "typesafe/jev-1.14".to_owned(),
            Some(server.uri()),
            None,
        )?;
        let overlay = SettingsOverlay::default();
        Decider::with_mode(&client, &self.persist, &overlay, POINT, mode)
            .ok_or_else(|| anyhow::anyhow!("no decider"))
    }

    async fn send(&self, messages: Value, floor: Option<&Decider>) -> anyhow::Result<Vec<i64>> {
        let body = serde_json::to_vec(&json!({ "messages": messages }))?;
        let is_tool_loop = self.asked.fetch_add(1, Ordering::SeqCst) > 0;
        let query = conversation_ask(&body, &[]).query;
        if let Some((key, _)) = self.snapshot.relevance.query_to_embed(&query).await {
            let relevance = &self.snapshot.relevance;
            relevance.cache_query("", "", key, vec![1.0]).await;
        }
        let cfg = RemindersConfig {
            inject_lessons: true,
            ..Default::default()
        };
        let request = SessionLessonsRequest {
            body_bytes: &body,
            session_id: &self.session,
            project_id: Some(1),
            is_tool_loop,
            turn_origin: &TurnOrigin::Primary,
            snapshot: &self.snapshot,
            cfg: &cfg,
            recall_injector_enabled: false,
            request_id: RequestId::next(),
            push_deps: &noop_push_deps(),
            audience: SessionAudience::Operator,
        };
        match apply_session_lessons_with_floor(request, &[], floor).await {
            RemindersOutcome::Appended {
                mut source_finding_ids,
                ..
            } => {
                source_finding_ids.sort_unstable();
                Ok(source_finding_ids)
            }
            RemindersOutcome::Unchanged => Ok(Vec::new()),
            other => Err(anyhow::anyhow!("unexpected outcome {other:?}")),
        }
    }

    async fn answered(&self, prompt: &str, floor: &Decider) -> anyhow::Result<Vec<i64>> {
        let messages = json!([{ "role": "user", "content": prompt }]);
        self.send(messages.clone(), Some(floor)).await?;
        wait_background(&self.session).await?;
        self.send(messages, Some(floor)).await
    }
}

fn both_fit() -> Value {
    reply_with_situations(&[(PLAIN, 0.9, None), (SITUATIONAL, 0.9, Some(0.9))])
}

#[tokio::test]
async fn situation_lesson_waits_for_an_answer_on_the_proxy_route() -> anyhow::Result<()> {
    let w = World::new().await?;
    let prompt = json!([{ "role": "user", "content": "start the release build" }]);
    assert_eq!(w.send(prompt, None).await?, [PLAIN], "no judge");

    let positive = stub(200, both_fit()).await;
    let shadow = w.decider(&positive, DecisionMode::Shadow)?;
    let given = w.answered("go on with the release build", &shadow).await?;
    assert_eq!(given, [PLAIN], "shadow mode");

    let failing = stub(500, json!({})).await;
    let broken = w.decider(&failing, DecisionMode::On)?;
    let given = w.answered("make the release build", &broken).await?;
    assert_eq!(given, [PLAIN], "a failed call");
    let calls = asked_bodies(&failing).await.len();
    let tool_step = json!([
        { "role": "user", "content": "make the release build" },
        { "role": "user", "content": [{ "type": "tool_result", "content": "ok" }] },
    ]);
    assert_eq!(w.send(tool_step, Some(&broken)).await?, [PLAIN]);
    wait_background(&w.session).await?;
    assert_eq!(
        asked_bodies(&failing).await.len(),
        calls,
        "a failed call is not repeated in the tool loop"
    );

    let on = w.decider(&positive, DecisionMode::On)?;
    let given = w.answered("finish the release build", &on).await?;
    assert_eq!(given, [PLAIN, SITUATIONAL]);
    Ok(())
}

#[tokio::test]
async fn situation_answer_counts_only_for_its_prompt_through_the_tool_loop() -> anyhow::Result<()> {
    let w = World::new().await?;
    let server = stub(200, both_fit()).await;
    let on = w.decider(&server, DecisionMode::On)?;
    let prompt =
        json!({ "role": "user", "content": "check the packaged binary of the release build" });
    let step = json!({ "role": "user", "content": [
        { "type": "tool_result", "content": "ok" },
        { "type": "text", "text": "<system-reminder>release build notes</system-reminder>" },
    ]});
    assert!(w.send(json!([prompt]), Some(&on)).await?.is_empty());
    wait_background(&w.session).await?;
    let given = w.send(json!([prompt, step, step]), Some(&on)).await?;
    assert_eq!(given, [PLAIN, SITUATIONAL]);
    assert_eq!(asked_bodies(&server).await.len(), 1);
    Ok(())
}
