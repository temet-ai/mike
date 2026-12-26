use super::{create_lesson, near_lessons};
use crate::analysis::embeddings::{RecordStatus, VerifiedRecord};
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistHandle, test_support};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const MODEL_A: &str = "model-a";
const MODEL_B: &str = "model-b";

fn unit_vector() -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    vector[0] = 1.0;
    vector
}

async fn daily_lesson(handle: &PersistHandle, project: i64, model: &str) -> anyhow::Result<i64> {
    let text = format!("Check the narrow suite before committing with {model}");
    let lesson = handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id: project,
            kind: "convention",
            text: &text,
            topic: None,
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    handle
        .lessons()
        .seed_daily(lesson.id, &unit_vector(), model)
        .await?;
    Ok(lesson.id)
}

#[tokio::test]
async fn near_lessons_model_changes_during_embedding_uses_the_vectors_model() -> anyhow::Result<()>
{
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = test_support::seed_project(handle.pool(), "near-lesson-model-change").await?;
    let first = daily_lesson(&handle, project, MODEL_A).await?;
    let other = daily_lesson(&handle, project, MODEL_B).await?;
    let server = MockServer::start().await;
    let mut config = ProxyConfig::for_tests_in_memory();
    config.embedding.enabled = true;
    config.embedding.url = server.uri();
    config.embedding.model = MODEL_A.to_owned();
    let state = AppState::new(config).await?;
    let embedding = state.embedding_service();
    embedding.attach_record_gate();
    embedding.record_verified(VerifiedRecord {
        record_id: 1,
        model: MODEL_A.to_owned(),
        url: server.uri(),
        chunk_max_chars: embedding.chunk_max_chars(),
        dim: 768,
    });
    let during_request = embedding.clone();
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .and(body_partial_json(json!({"model": MODEL_A})))
        .respond_with(move |_: &Request| {
            during_request.apply_setting("embedding.model", &json!(MODEL_B));
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": [{"embedding": unit_vector()}]}))
        })
        .expect(1)
        .mount(&server)
        .await;

    let found = near_lessons(&state, &handle, project, "Run the narrow suite", 0).await;

    assert_eq!(embedding.model_name(), MODEL_B);
    assert!(matches!(embedding.record_status(), RecordStatus::Stale(_)));
    let ids: Vec<i64> = found.iter().map(|lesson| lesson.id).collect();
    assert_eq!(ids, vec![first]);
    assert!(!ids.contains(&other));
    server.verify().await;
    db.cleanup().await
}

const RULE: &str = "Run the narrow suite before committing";

async fn post_lesson(
    state: &AppState,
    session: Option<&str>,
    text: &str,
) -> anyhow::Result<StatusCode> {
    let body = serde_json::from_value(json!({
        "project_path": "(no project)",
        "kind": "correction",
        "text": text,
        "session_id": session,
    }))?;
    Ok(
        match create_lesson(State(state.clone()), Json(body)).await {
            Ok((status, _)) => status,
            Err(response) => response.status(),
        },
    )
}

#[tokio::test]
async fn create_lesson_without_a_project_writes_nothing_on_the_sentinel() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = test_support::seed_project(handle.pool(), "create-lesson-project").await?;
    let sentinel = handle.sentinel_project_id().await?;
    let unplaced = uuid::Uuid::new_v4().to_string();
    let placed = uuid::Uuid::new_v4();
    test_support::seed_two_sessions(handle.pool(), &unplaced, &placed.to_string(), sentinel)
        .await?;
    handle
        .assign_session_project(placed, "create-lesson-project")
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());

    assert_eq!(
        post_lesson(&state, None, RULE).await?,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post_lesson(&state, Some(&unplaced), RULE).await?,
        StatusCode::NOT_FOUND
    );
    let placed = placed.to_string();
    assert_eq!(
        post_lesson(&state, Some(&placed), &format!("{RULE}\naudience: all")).await?,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post_lesson(&state, Some(&placed), &format!("{RULE}\naudience: any")).await?,
        StatusCode::CREATED
    );
    let kept: (String, String, String, String) = sqlx::query_as(
        "SELECT l.text, l.audience, e.value, e.writer FROM memory.lessons l
           JOIN decisions.evidence e ON e.point = 'lesson_audience'
            AND e.source = 'authored_audience' AND e.item_key = 'lesson:' || l.id || '/rev:1'",
    )
    .fetch_one(handle.pool())
    .await?;
    let expected = (RULE, "any", "any", "session");
    assert_eq!(
        (
            kept.0.as_str(),
            kept.1.as_str(),
            kept.2.as_str(),
            kept.3.as_str()
        ),
        expected,
        "the line is no part of the rule"
    );
    let projects: Vec<i64> = sqlx::query_scalar("SELECT project_id FROM memory.lessons")
        .fetch_all(handle.pool())
        .await?;
    assert_eq!(projects, vec![project]);
    db.cleanup().await
}

async fn record(state: &AppState, text: &str) -> anyhow::Result<(i64, bool, String)> {
    let body = serde_json::from_value(json!({
        "project_path": "create-lesson-shape",
        "kind": "convention",
        "text": text,
    }))?;
    let created = create_lesson(State(state.clone()), Json(body)).await;
    let Ok((_, Json(created))) = created else {
        anyhow::bail!("the lesson was not stored");
    };
    let Some(shape) = created.shape else {
        anyhow::bail!("the answer names no shape");
    };
    Ok((created.lesson.id, shape.held, shape.message))
}

#[tokio::test]
async fn create_lesson_worded_like_a_status_is_injected_as_the_person_wrote_it()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    test_support::seed_project(handle.pool(), "create-lesson-shape").await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.judge_lessons = true;
    state.in_force.set_toggles(toggles);

    let mut recorded = Vec::new();
    for text in [
        "Committed migrations are never edited.",
        "Since 2026-12-01 deploy with scripts/ship, never by hand.",
        "Build from d723bc97ab or later, older ones lose mail.",
    ] {
        let (id, held, message) = record(&state, text).await?;
        assert!(!held, "{text}");
        assert!(message.contains("injected as written"), "{message}");
        let finding = handle.lessons().shape_finding(id).await?;
        assert_eq!(finding.and_then(|f| f.resolution).as_deref(), Some("kept"));
        recorded.push(id);
    }
    let too_long = "Verify every claim against the running system. ".repeat(20);
    let (_, held, _) = record(&state, &too_long).await?;
    assert!(held);

    let injected = handle.lessons().list_project_injectable_lessons().await?;
    let mut ids: Vec<i64> = injected.iter().map(|lesson| lesson.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, recorded);
    db.cleanup().await
}
