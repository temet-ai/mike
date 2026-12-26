use std::time::Duration;

use mike_base::llm::decisions::ours::local::in_prompt;
use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::questions::{key, situation_key};
use super::rows::{ForPrompt, keep_for_prompt, keep_rows};
use super::{Candidate, Context, POINT};
use crate::lesson_delivery::supply_tally::SupplyTally;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionMode;
use crate::llm::decisions::typed_stub;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

pub async fn shared_db() -> anyhow::Result<TestDbHandle> {
    TestDb::bootstrap()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?
        .acquire()
        .await
}

pub fn reply(chances: &[(i64, f64)]) -> Value {
    let plain: Vec<_> = chances.iter().map(|(id, p)| (*id, *p, None)).collect();
    reply_with_situations(&plain)
}

pub fn reply_with_situations(chances: &[(i64, f64, Option<f64>)]) -> Value {
    let noul = |p: f64| json!({"type": "noul", "noul": p});
    let mut answers = serde_json::Map::new();
    for (id, fits, met) in chances {
        answers.insert(key(*id), noul(*fits));
        if let Some(met) = met {
            answers.insert(situation_key(*id), noul(*met));
        }
    }
    json!({
        "model": "small-1",
        "answers": answers,
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

pub async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

pub fn decider(server: &MockServer, persist: &PersistHandle) -> Decider {
    Decider::with_mode(
        persist,
        &typed_stub::overlay(&server.uri()),
        POINT,
        DecisionMode::On,
    )
}

pub async fn asked_bodies(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| String::from_utf8_lossy(&request.body).into_owned())
        .collect()
}

struct Row {
    id: i64,
    text: &'static str,
}

fn row_candidate(row: &Row) -> Candidate<'_> {
    Candidate {
        id: row.id,
        kind: "correction",
        text: row.text,
        situational: false,
        topic_line: false,
    }
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            id: 1,
            text: "use scripts/cx",
        },
        Row {
            id: 2,
            text: "never cargo clean",
        },
    ]
}

fn ids(rows: &[Row]) -> Vec<i64> {
    rows.iter().map(|row| row.id).collect()
}

#[tokio::test]
async fn keep_rows_without_a_decider_returns_every_row() {
    let context = Context {
        session: "supply-rows-off",
        text: "editing the parser",
        ..Context::default()
    };
    let kept = keep_rows(None, &context, rows(), row_candidate).await;
    assert_eq!(ids(&kept), vec![1, 2]);
}

#[tokio::test]
async fn keep_rows_on_keeps_rows_at_the_floor_and_holds_the_rest() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2)])).await;
    let decider = decider(&server, &persist);
    let session = ready_session(&persist).await?;
    let context = Context {
        session: &session,
        text: "editing the parser",
        ..Context::default()
    };
    let kept = keep_rows(Some(&decider), &context, rows(), row_candidate).await;
    assert_eq!(ids(&kept), vec![1]);
    assert!(super::is_held(&session, 2));
    assert!(!super::is_held(&session, 1));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn keep_rows_failing_call_returns_every_row() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let server = stub(500, json!({})).await;
    let decider = decider(&server, &persist);
    let session = ready_session(&persist).await?;
    let context = Context {
        session: &session,
        text: "editing the parser",
        ..Context::default()
    };
    let kept = keep_rows(Some(&decider), &context, rows(), row_candidate).await;
    assert_eq!(ids(&kept), vec![1, 2]);
    assert!(!super::is_held(&session, 1) && !super::is_held(&session, 2));
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn keep_rows_does_not_ask_again_about_a_held_row() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let server = stub(200, reply(&[(1, 0.9), (2, 0.2)])).await;
    let decider = decider(&server, &persist);
    let session = ready_session(&persist).await?;
    let context = Context {
        session: &session,
        text: "editing the parser",
        ..Context::default()
    };
    keep_rows(Some(&decider), &context, rows(), row_candidate).await;
    let second = keep_rows(Some(&decider), &context, rows(), row_candidate).await;
    assert_eq!(ids(&second), vec![1]);
    let bodies = asked_bodies(&server).await;
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].contains("lesson_2"));
    persist.pool().close().await;
    db.cleanup().await
}

type Waiting = (i64, bool);

fn waiting((id, situational): &Waiting) -> Candidate<'_> {
    Candidate {
        id: *id,
        kind: "correction",
        text: "a rule",
        situational: *situational,
        topic_line: false,
    }
}

async fn in_time(decider: &Decider, session: &str, rows: &[Waiting]) -> ForPrompt<Waiting> {
    let context = Context {
        session,
        text: "editing the parser",
        ..Context::default()
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    let kept = keep_for_prompt(Some(decider), context, rows.to_vec(), waiting);
    in_prompt(Uuid::new_v4(), deadline, kept).await
}

#[tokio::test]
async fn a_lesson_without_room_for_both_questions_is_no_negative_and_has_its_next_chance()
-> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let session = ready_session(&persist).await?;
    let (plain, other, situational) = ((1, false), (2, false), (3, true));

    let full = stub(200, reply(&[(1, 0.9), (2, 0.9)])).await;
    let first = in_time(
        &decider(&full, &persist),
        &session,
        &[plain, other, situational],
    )
    .await;
    assert_eq!(first.rows, [plain, other], "no ordinary lesson gives way");
    assert_eq!((first.no_room, first.no_answer, first.not_yet), (1, 0, 0));
    let bodies = asked_bodies(&full).await;
    assert!(bodies.iter().all(|body| !body.contains("lesson_3")));
    let mut tally = SupplyTally::default();
    tally.jev_kept(3, &first);
    let counted = (tally.supplied, tally.over_budget, tally.jev_held);
    assert_eq!(counted, (2, 1, 0));

    let room = stub(200, reply_with_situations(&[(3, 0.9, Some(0.9))])).await;
    let next = in_time(&decider(&room, &persist), &session, &[situational]).await;
    assert_eq!((next.rows, next.no_room), (vec![situational], 0));
    persist.pool().close().await;
    db.cleanup().await
}

pub(crate) async fn ready_session(persist: &PersistHandle) -> anyhow::Result<String> {
    let project = persist.sentinel_project_id().await?;
    ready_session_in_project(persist, project).await
}

pub(crate) async fn ready_session_in_project(
    persist: &PersistHandle,
    project: i64,
) -> anyhow::Result<String> {
    let uuid = uuid::Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, kind, first_seen, last_seen)
         VALUES ($1, $2, 'interactive', now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    persist
        .id_cache
        .remember_session(persist.id_cache.session_epoch(), uuid, id);
    crate::session_state::actors::calls::remember(persist.actor_views(&[id]).await?);
    Ok(uuid.to_string())
}

pub(crate) async fn wait_background(session: &str) -> anyhow::Result<()> {
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::background::wait_for(session, super::decided::context_of(session)),
    )
    .await?;
    Ok(())
}
