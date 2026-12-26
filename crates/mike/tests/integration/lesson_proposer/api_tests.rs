use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use mike::store::persistence::lessons_repo::LessonsPersist as _;
use serde_json::{Value, json};

use tower::ServiceExt;

use crate::turn_facts::{Fixture, NewTurn, Req, attach, fixture, insert_request, insert_turn};

use mike::api::manifest::inspect_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use mike::store::persistence::PersistHandle;
use mike::store::persistence::lessons::proposals::{
    EvidenceWrite, NewCandidateLesson, ProposalSource,
};

type Review = (String, String, String);

async fn router_on(database_url: &str) -> anyhow::Result<Router> {
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        "https://api.anthropic.com",
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:9989",
        "--persist-enabled",
        "1",
        "--database-url",
        database_url,
    ])?;
    let state = AppState::new(config).await?;
    Ok(inspect_router(state))
}

async fn post(
    router: &Router,
    path: &str,
    body: Value,
    with_origin: bool,
) -> anyhow::Result<(StatusCode, Value)> {
    let mut builder = Request::builder()
        .header("host", "127.0.0.1:9989")
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if with_origin {
        builder = builder.header("origin", "http://127.0.0.1:9990");
    }
    let response = router
        .clone()
        .oneshot(builder.body(Body::from(body.to_string()))?)
        .await?;
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await?;
    let parsed = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    Ok((status, parsed))
}

async fn shown(router: &Router, lesson_id: i64) -> anyhow::Result<Value> {
    let request = Request::builder()
        .header("host", "127.0.0.1:9989")
        .uri(format!("/api/improvement/lessons/{lesson_id}"))
        .body(Body::empty())?;
    let response = router.clone().oneshot(request).await?;
    anyhow::ensure!(response.status() == StatusCode::OK, "{}", response.status());
    let bytes = to_bytes(response.into_body(), usize::MAX).await?;
    let mut body: Value = serde_json::from_slice(&bytes)?;
    Ok(body["candidate"].take())
}

async fn send_twice(f: &Fixture, lesson_id: i64, requests: [i64; 2]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_injections (lesson_id, request_id, session_id, lane_id)
         SELECT $1, r.id, r.session_id, (SELECT min(id) FROM memory.lesson_injection_lanes)
           FROM requests.requests r WHERE r.id = ANY($2)",
    )
    .bind(lesson_id)
    .bind(&requests[..])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn seed_pending_lesson(f: &Fixture, base_id: i64) -> anyhow::Result<(i64, i64)> {
    insert_request(f, &Req::primary(base_id, 0, "please run the tests")).await?;
    let turn = insert_turn(f, &NewTurn::closed(base_id, base_id, 0, 30)).await?;
    attach(f, turn, &[base_id]).await?;
    let verdict_id: i64 = sqlx::query_scalar(
        "INSERT INTO memory.turn_verdicts
            (operator_turn_id, session_id, mode, rubric_version, input_builder_version, model,
             reaction, delivery, confidence, rationale, unmet_ask, evidence_quality, as_of, input_text)
         VALUES ($1, $2, 'live', 'v2', 'judge-input-v2.1', 'm',
                 'corrected', 'delivered', 0.9, 'skipped a step', 'run the tests', 'verified',
                 now(), 'input')
         RETURNING id",
    )
    .bind(turn)
    .bind(f.session_id)
    .fetch_one(f.handle.pool())
    .await?;
    let empty = json!([]);
    let lesson_id = f
        .handle
        .lessons()
        .create_candidate_lesson(
            NewCandidateLesson {
                from_finds: None,
                kind: "correction",
                text: "always run the tests before claiming they pass",
                source_turn_id: turn,
                session_db_id: f.session_id,
                request_id: None,
                embedding: &vec![0.01_f32; 768],
                embedding_model: "test-embedder",
                shape: None,
                relations: &[],
                placement: None,
            },
            EvidenceWrite {
                source: ProposalSource::Verdict(verdict_id),
                operator_turn_id: turn,
                lesson_id: None,
                similar: &empty,
                model: "test-model",
                cost_usd: None,
                generation_id: None,
                reason: "generalises",
            },
        )
        .await?
        .ok_or_else(|| anyhow::anyhow!("the session has no project"))?;
    Ok((lesson_id, turn))
}

async fn lesson_stage(handle: &PersistHandle, lesson_id: i64) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT ls.code FROM memory.lessons l JOIN memory.lesson_stages ls ON ls.id = l.stage_id WHERE l.id = $1",
    )
    .bind(lesson_id)
    .fetch_one(handle.pool())
    .await?)
}

async fn reviews_of(handle: &PersistHandle, lesson_id: i64) -> anyhow::Result<Vec<Review>> {
    Ok(sqlx::query_as(
        "SELECT e.value, e.writer, s.role
           FROM decisions.evidence e
           JOIN decisions.learning_sources s
             ON s.point = e.point AND s.axis = e.axis AND s.source = e.source
          WHERE e.point = 'lesson_shape' AND e.item_key LIKE 'lesson:' || $1 || '/%'
          ORDER BY e.id",
    )
    .bind(lesson_id)
    .fetch_all(handle.pool())
    .await?)
}

async fn decide(
    router: &Router,
    (lesson, decision): (i64, &str),
    body: Value,
    in_the_web_app: bool,
) -> anyhow::Result<StatusCode> {
    let path = format!("/api/improvement/lessons/{lesson}/{decision}");
    let (status, said) = post(router, &path, body, in_the_web_app).await?;
    if status == StatusCode::OK {
        let stage = if decision == "approve" {
            "daily"
        } else {
            "archived"
        };
        assert_eq!(said["stage"], stage, "body: {said}");
    }
    Ok(status)
}

fn review(value: &str) -> Review {
    (value.to_owned(), "operator".to_owned(), "review".to_owned())
}

#[tokio::test]
async fn approve_sets_stage_daily_and_says_whether_it_came_from_the_web_app() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let router = router_on(&f.db.database_url).await?;
    let (lesson_id, turn) = seed_pending_lesson(&f, 50_100).await?;

    let status = decide(&router, (lesson_id, "approve"), json!({}), false).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lesson_stage(&f.handle, lesson_id).await?, "daily");

    insert_request(&f, &Req::primary(50_101, 40, "and the docs")).await?;
    send_twice(&f, lesson_id, [50_100, 50_101]).await?;
    let filed = f.handle.lessons();
    filed
        .file_lesson_by_hand(lesson_id, Some("tests"), Some("any"))
        .await?;
    let lesson = shown(&router, lesson_id).await?;
    assert_eq!(
        (&lesson["topic"], &lesson["audience"]),
        (&json!("tests"), &json!("any"))
    );
    assert_eq!(lesson.get("audience_role"), Some(&Value::Null));
    assert_eq!(lesson["approved_by"], "api");
    assert!(reviews_of(&f.handle, lesson_id).await?.is_empty());
    assert!(lesson["went_live_at"].is_string(), "{lesson}");
    assert_eq!(lesson["archived_at"], Value::Null);
    assert_eq!(lesson["measured_from"], 20);
    assert_eq!(lesson["measured_days"], 14);
    assert_eq!(lesson["injections"]["count"], 2);
    assert_eq!(lesson["injections"]["sessions"], 1);
    assert_eq!(lesson["cases_left_out"], 0);
    assert_eq!(lesson["corrections_behind"], 1);
    let cases = lesson["cases"].as_array().map_or(0, Vec::len);
    assert_eq!(cases, 1);
    assert_eq!(lesson["cases"][0]["kind"], "correction");
    assert_eq!(lesson["cases"][0]["turn_id"], turn);

    let (in_the_web_app, _) = seed_pending_lesson(&f, 50_500).await?;
    let status = decide(&router, (in_the_web_app, "approve"), json!({}), true).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        shown(&router, in_the_web_app).await?["approved_by"],
        "operator"
    );
    assert_eq!(
        reviews_of(&f.handle, in_the_web_app).await?,
        [review("true")],
        "kept for review, never for a fit"
    );
    f.db.cleanup().await?;
    Ok(())
}

async fn gold_labels(handle: &PersistHandle) -> anyhow::Result<Vec<(i64, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT subject_id, axis, label FROM eval.labels
          WHERE subject_kind = 'turn' AND tier = 'gold'",
    )
    .fetch_all(handle.pool())
    .await?)
}

#[tokio::test]
async fn reject_archives_and_writes_a_gold_label_or_a_review_only_from_the_web_app()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let router = router_on(&f.db.database_url).await?;
    let (wrong, _) = seed_pending_lesson(&f, 50_200).await?;
    let status = decide(
        &router,
        (wrong, "reject"),
        json!({"reason": "wrong"}),
        false,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(lesson_stage(&f.handle, wrong).await?, "archived");
    let lesson = shown(&router, wrong).await?;
    assert_eq!(lesson["archived_reason"], "rejected_by_operator");
    assert!(lesson["archived_at"].is_string(), "{lesson}");
    assert_eq!(lesson["went_live_at"], Value::Null);

    let (uncorrected, turn) = seed_pending_lesson(&f, 50_300).await?;
    let reason = json!({"reason": "not_a_correction"});
    let status = decide(&router, (uncorrected, "reject"), reason.clone(), false).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(lesson_stage(&f.handle, uncorrected).await?, "raw");
    assert_eq!(gold_labels(&f.handle).await?.len(), 0);
    let status = decide(&router, (uncorrected, "reject"), reason, true).await?;
    assert_eq!(status, StatusCode::OK);
    let label = (turn, "reaction".to_owned(), "accepted".to_owned());
    assert_eq!(gold_labels(&f.handle).await?, [label]);

    let (status_only, _) = seed_pending_lesson(&f, 50_600).await?;
    let reason = json!({"reason": "only_a_status"});
    let status = decide(&router, (status_only, "reject"), reason, true).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reviews_of(&f.handle, status_only).await?, [review("false")]);
    f.db.cleanup().await?;
    Ok(())
}
