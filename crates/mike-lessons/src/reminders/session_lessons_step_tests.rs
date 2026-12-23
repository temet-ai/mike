use std::collections::{HashMap, HashSet};

use bytes::Bytes;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::session_lessons_stage::SessionLessonsStage;
use super::stage_test_support::{StageCtxFixture, make_ctx, sample_request};
use crate::extract::request::TurnOrigin;
use crate::filter::FilterConfig;
use crate::lesson_cache::marks::ChangeMark;
use crate::lesson_cache::relevance::VectorsKey;
use crate::lesson_worker::LessonSnapshot;
use crate::pipeline::{RequestStage, StageBody};
use crate::state::AppState;
use crate::store::models::RequestId;
use crate::types::ToolCall;

const PROJECT: i64 = 1;
const PROMPT: &str = "tidy the release notes";
const PKILL_LESSON: &str =
    "Never stop herdr-app with pkill -f: the pattern also matches the terminal it runs in";

fn vector_for(text: &str) -> [f32; 2] {
    if text.contains("pkill") {
        [1.0, 0.0]
    } else {
        [0.0, 1.0]
    }
}

async fn embedder() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .respond_with(|request: &Request| {
            let inputs = request
                .body_json::<Value>()
                .ok()
                .and_then(|body| body["input"].as_array().cloned())
                .unwrap_or_default();
            let vectors: Vec<Value> = inputs
                .iter()
                .map(|text| json!({"embedding": vector_for(text.as_str().unwrap_or_default())}))
                .collect();
            ResponseTemplate::new(200).set_body_json(json!({"data": vectors}))
        })
        .mount(&server)
        .await;
    server
}

fn embed_through(state: &AppState, server: &MockServer) {
    for (key, value) in [
        ("embedding.url", json!(server.uri())),
        ("embedding.model", json!("m")),
        ("embedding.enabled", json!(true)),
    ] {
        state.embedding_service.apply_setting(key, &value);
    }
}

fn model(state: &AppState) -> String {
    let service = &state.embedding_service;
    format!("{}:{}", service.url(), service.model_name())
}

async fn embedded_snapshot(state: &AppState) -> LessonSnapshot {
    let snapshot = LessonSnapshot::from_pairs([(
        PROJECT,
        vec![("correction".to_owned(), PKILL_LESSON.to_owned())],
    )]);
    let model = model(state);
    let vectors = VectorsKey {
        model_name: "m".to_owned(),
        fingerprint: ChangeMark {
            generation: 1,
            expired: 0,
        },
        eligible: HashSet::from([1]),
    };
    let documents = HashMap::from([(1, vector_for(PKILL_LESSON).to_vec())]);
    let relevance = &snapshot.relevance;
    relevance
        .take_pending(&model, Some((vectors, documents)))
        .await;
    if let Some((key, text)) = relevance.query_to_embed(PROMPT).await {
        relevance
            .cache_query(&model, &model, key, vector_for(&text).to_vec())
            .await;
    }
    snapshot
}

fn tool_step(command: &str) -> Value {
    json!({"messages": [
        {"role": "user", "content": PROMPT},
        {"role": "assistant", "content": [
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": command}}
        ]},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": "done"}
        ]}
    ]})
}

async fn sent_after(
    state: &AppState,
    snapshot: &LessonSnapshot,
    (session, body): (&str, &Value),
) -> anyhow::Result<String> {
    let mut toggles = (*state.resolve_session_toggles(session)).clone();
    toggles
        .features
        .update::<crate::features_settings::RemindersOverlay>(|o| o.inject_lessons = true);
    let filter_cfg = FilterConfig::default();
    let ctx = make_ctx(StageCtxFixture {
        state,
        session_toggles: &toggles,
        filter_cfg: &filter_cfg,
        lesson_snapshot: snapshot,
        turn_origin: &TurnOrigin::Primary,
        session_id: session,
        cwd: "proj",
        project_id: Some(PROJECT),
        is_tool_loop: true,
        subagent_persona: None,
    });
    let mut stage_body = StageBody::new(Bytes::from(serde_json::to_vec(body)?), "orig".to_owned());
    SessionLessonsStage.apply(&ctx, &mut stage_body).await;
    Ok(String::from_utf8_lossy(stage_body.body()).into_owned())
}

#[tokio::test]
async fn apply_session_lessons_last_tool_call_pkill_supplies_its_lesson() -> anyhow::Result<()> {
    let server = embedder().await;
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    embed_through(&state, &server);
    let snapshot = embedded_snapshot(&state).await;

    let harmless = tool_step("git log --oneline");
    let sent = sent_after(&state, &snapshot, ("lesson-step-harmless", &harmless)).await?;
    assert!(!sent.contains(PKILL_LESSON), "{sent}");

    let pkill = tool_step("pkill -f \"herdr-app$\"");
    let sent = sent_after(&state, &snapshot, ("lesson-step-pkill", &pkill)).await?;
    assert!(sent.contains(PKILL_LESSON), "{sent}");
    Ok(())
}

async fn asked_texts(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter_map(|request| request.body_json::<Value>().ok())
        .filter_map(|body| body["input"].as_array().cloned())
        .flatten()
        .filter_map(|text| text.as_str().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn session_lessons_stage_step_not_embedded_embeds_it_once_on_the_request()
-> anyhow::Result<()> {
    let server = embedder().await;
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    embed_through(&state, &server);
    let snapshot = embedded_snapshot(&state).await;
    let step = tool_step("git log --oneline");
    for _ in 0..2 {
        sent_after(&state, &snapshot, ("lesson-step-once", &step)).await?;
    }
    let asked = asked_texts(&server).await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("Bash git log --oneline"), "{asked:?}");
    Ok(())
}

#[tokio::test]
async fn session_lessons_stage_without_an_embedding_service_leaves_a_tool_step_unchanged()
-> anyhow::Result<()> {
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let snapshot = LessonSnapshot::from_pairs([(
        PROJECT,
        vec![("correction".to_owned(), PKILL_LESSON.to_owned())],
    )]);
    let step = tool_step("pkill -f \"herdr-app$\"");
    let sent = sent_after(&state, &snapshot, ("lesson-step-no-embedder", &step)).await?;
    assert_eq!(serde_json::from_str::<Value>(&sent)?, step);
    Ok(())
}

#[tokio::test]
async fn session_lessons_stage_continue_body_matches_the_captured_call_it_answers()
-> anyhow::Result<()> {
    let server = embedder().await;
    let state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    embed_through(&state, &server);
    let snapshot = embedded_snapshot(&state).await;
    let session = "lesson-step-continue";
    let mut asked = sample_request(RequestId::next(), session);
    asked.human_prompt = PROMPT.to_owned();
    asked.turn_origin = "primary".to_owned();
    asked.tool_calls = vec![ToolCall {
        tool_id: "t1".to_owned(),
        name: "Bash".to_owned(),
        input_json: json!({"command": "pkill -f \"herdr-app$\""}).to_string(),
        complete: true,
    }];
    state.store.write().await.insert(asked);
    let answered = json!({"thread": {"type": "continue"}, "messages": [
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "is_error": null, "content": "done"}
        ]}
    ]});
    let sent = sent_after(&state, &snapshot, (session, &answered)).await?;
    assert!(sent.contains(PKILL_LESSON), "{sent}");
    Ok(())
}
