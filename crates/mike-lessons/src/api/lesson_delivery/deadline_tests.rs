use axum::body::{Body, Bytes, to_bytes};
use futures::stream;
use serde_json::{Value, json};

use super::*;
use crate::config::ProxyConfig;

#[test]
fn prompt_budget_reserves_transport_and_clamps_to_server_limit() {
    assert_eq!(budget(None, 0), SERVER_CAP);
    assert_eq!(budget(Some(i64::MAX), 0), SERVER_CAP);
    assert_eq!(budget(Some(300), 100), Duration::from_millis(150));
    assert_eq!(budget(Some(150), 100), Duration::ZERO);
    assert_eq!(budget(Some(i64::MIN), 100), Duration::ZERO);
}

#[test]
fn model_that_is_not_text_is_left_out_and_the_request_still_reads() -> anyhow::Result<()> {
    for (sent, told) in [
        (json!("claude-opus-5-6"), Some("claude-opus-5-6")),
        (json!({"id": "claude-opus-5-6"}), None),
        (Value::Null, None),
    ] {
        let body = json!({"session": "s", "project": "p", "prompt": "x", "model": sent});
        let request: ForPromptRequest = serde_json::from_value(body)?;
        assert_eq!(request.model.as_str(), told);
    }
    let without = json!({"session": "s", "project": "p", "prompt": "x"});
    let request: ForPromptRequest = serde_json::from_value(without)?;
    assert_eq!(request.model.as_str(), None);
    Ok(())
}

fn post(body: Body) -> Result<Request, axum::http::Error> {
    Request::post("/api/lessons/for-prompt")
        .header("content-type", "application/json")
        .body(body)
}

async fn skipped(response: Response, why: &str) -> anyhow::Result<()> {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-mike-outcome"], why);
    let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 2048).await?)?;
    assert_eq!(body["lessons"], json!([]));
    assert_eq!(body["memory_topics"], json!([]));
    for key in [
        "topic_catalog",
        "memory_grammar",
        "memory_keeper",
        "memory_keeper_hash",
    ] {
        assert_eq!(body.get(key), Some(&Value::Null));
    }
    Ok(())
}

#[tokio::test]
async fn admission_full_or_deadline_expired_skips_before_parsing() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let admission = Semaphore::new(0);
    let busy = serve(&state, post(Body::empty())?, &admission).await;
    skipped(busy, "busy").await?;
    admission.add_permits(1);
    let mut req = post(Body::empty())?;
    req.headers_mut()
        .insert("x-mike-deadline-ms", HeaderValue::from_static("1"));
    skipped(serve(&state, req, &admission).await, "deadline").await?;
    let invalid = post(Body::from(
        r#"{"session":"bad","project":"p","prompt":"x"}"#,
    ))?;
    assert_eq!(
        serve(&state, invalid, &admission).await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(admission.available_permits(), 1);
    Ok(())
}

#[tokio::test]
async fn prompt_that_stalls_during_decode_keeps_one_deadline_and_releases_its_slot()
-> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    tokio::time::pause();
    let admission = Semaphore::new(1);
    let body = Body::from_stream(stream::pending::<Result<Bytes, std::io::Error>>());
    let mut answer = std::pin::pin!(serve(&state, post(body)?, &admission));
    assert!(futures::poll!(&mut answer).is_pending());
    assert_eq!(admission.available_permits(), 0);
    tokio::time::advance(SERVER_CAP - Duration::from_millis(1)).await;
    assert!(futures::poll!(&mut answer).is_pending());
    tokio::time::advance(Duration::from_millis(1)).await;
    skipped(answer.await, "deadline").await?;
    assert_eq!(admission.available_permits(), 1);
    Ok(())
}

const MODEL: &str = "claude-opus-5-6";

fn comparison(session_id: i64, id: i64) -> anyhow::Result<crate::lesson_cache::LessonSnapshot> {
    use crate::api::lesson_delivery::supply_calls_tests::{PROJECT_ID, snapshot};
    use crate::lesson_cache::snapshot::{ModelGuidance, ModelOffer};
    use crate::reminders::supply_floor::let_through::dice;

    let mut snap = snapshot(&[id], None);
    let lesson = &snap.for_project(Some(PROJECT_ID))[0];
    let family = (0..200)
        .map(|n| format!("run:{n}"))
        .find(|family| {
            dice(&format!(
                "model_need:{family}:{MODEL}:{id}:{}",
                lesson.revision
            )) >= 0.2
        })
        .ok_or_else(|| anyhow::anyhow!("no family for a withheld draw"))?;
    let offer = ModelOffer {
        project_id: PROJECT_ID,
        revision: lesson.revision,
        text: lesson.text.clone(),
        kind: lesson.kind.clone(),
        audience: lesson.audience.clone(),
        chance: 0.2,
    };
    snap.model_guidance = std::sync::Arc::new(ModelGuidance {
        read_at: Some(std::time::Instant::now()),
        families: [(session_id, (family, "interactive".into()))].into(),
        offers: [((id, MODEL.into(), "interactive".into()), offer)].into(),
    });
    Ok(snap)
}

#[tokio::test]
async fn tether_prompts_draw_only_for_the_exact_model_on_that_request() -> anyhow::Result<()> {
    use crate::api::lesson_delivery::supply_calls_tests::{interactive, judged_by, route_on};
    use crate::reminders::supply_floor::rows_tests::{reply, stub};
    use crate::store::persistence::supplied_items::tests::Fixture;
    use mike_base::extract::request::TurnOrigin;

    let f = Fixture::shared().await?;
    let session_id: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(f.session)
            .fetch_one(f.handle.pool())
            .await?;
    let id = f.lessons[0];
    let snap = comparison(session_id, id)?;
    let state = route_on(&f, snap).await?;
    let server = stub(200, reply(&[(id, 0.9)])).await;
    interactive(&f).await?;
    judged_by(&state, &server)?;
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("no persistence"))?;
    persist
        .id_cache
        .remember_session(persist.id_cache.session_epoch(), f.session, session_id);
    let session = f.session.to_string();
    client_model::seen(&session, (&TurnOrigin::Primary, false), Some(MODEL));
    for (model, held) in [
        (Some("claude-opus-5-6[1m]"), true),
        (Some("claude-opus-5-5"), false),
        (Some("opus"), false),
        (None, false),
    ] {
        let mut body = json!({
            "session": session, "project": "/srv/project", "prompt": "make fmt before committing",
            "card": false, "held": [], "held_versions": {}, "placed_versions": {}
        });
        if let Some(name) = model {
            body["model"] = json!(name);
        }
        let mut request = post(Body::from(body.to_string()))?;
        request
            .headers_mut()
            .insert("x-mike-client", HeaderValue::from_static("tether"));
        let answer = post_for_prompt(State(state.clone()), request).await;
        assert_eq!(answer.headers()["x-mike-outcome"], "ok", "{model:?}");
        let body: Value = serde_json::from_slice(&to_bytes(answer.into_body(), 65_536).await?)?;
        if held {
            assert_eq!(body["lessons"], json!([]), "{model:?}");
        } else {
            assert_eq!(body["lessons"][0]["id"], id, "{model:?}");
        }
    }
    state.tracker.close();
    state.tracker.wait().await;
    crate::llm::decisions::trace::settled(persist).await;
    let draws = async {
        loop {
            let rows: Vec<bool> = sqlx::query_scalar(
                "SELECT drawn FROM decisions.lesson_draws
                  WHERE session_id = $1 AND lesson_id = $2 AND stage = 'model_need'",
            )
            .bind(session_id)
            .bind(id)
            .fetch_all(persist.pool())
            .await?;
            if !rows.is_empty() {
                return anyhow::Ok(rows);
            }
            tokio::task::yield_now().await;
        }
    };
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), draws).await??,
        [false]
    );
    f._db.cleanup().await
}
