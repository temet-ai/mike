use std::collections::HashMap;

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::response::Response;
use serde_json::{Value, json};

use super::super::post_for_prompt;
use super::super::supply_calls_tests::{interactive, judged_by, route_on, snapshot};
use crate::lesson_cache::relevance::VectorsKey;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::{ChangeMark, ChosenBy, LessonSnapshot};
use crate::reminders::supply_floor::rows_tests::stub;
use crate::reminders::supply_floor::step::key;
use crate::state::AppState;
use crate::store::persistence::supplied_items::tests::Fixture;

const STEP: &str = "Editing db/migrations/002.sql";

fn body(session: &str, tools: Value) -> Value {
    json!({
        "session": session,
        "project": "/srv/project",
        "prompt": "fix the issue",
        "card": false,
        "refresh": true,
        "tool_context": tools,
    })
}

fn edited() -> Value {
    json!({
        "boundary": "post_tool_batch",
        "tools": ["Edit"],
        "paths": ["db/migrations/002.sql"],
        "stages": ["edit"],
    })
}

async fn post(state: &AppState, client: &str, body: &Value) -> anyhow::Result<Response> {
    let request = Request::post("/api/lessons/for-prompt")
        .header("content-type", "application/json")
        .header("x-mike-client", client)
        .body(Body::from(body.to_string()))?;
    Ok(post_for_prompt(State(state.clone()), request).await)
}

async fn lessons(response: Response) -> anyhow::Result<(bool, Vec<i64>, Value)> {
    let served = response.headers().contains_key("x-mike-tool-lessons");
    let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 65_536).await?)?;
    let ids = body["lessons"].as_array().into_iter().flatten();
    let ids = ids.filter_map(|lesson| lesson["id"].as_i64()).collect();
    Ok((served, ids, body))
}

async fn near_the_step(state: &AppState, f: &Fixture) {
    placed_at(state, f, [vec![0.8, 0.6], vec![0.1, 0.9]]).await;
}

async fn placed_at(state: &AppState, f: &Fixture, vectors: [Vec<f32>; 2]) {
    let relevance = state.lesson_cache.load().relevance.clone();
    let documents: HashMap<i64, Vec<f32>> = f.lessons.iter().copied().zip(vectors).collect();
    let held = VectorsKey {
        model_name: "m".to_owned(),
        fingerprint: ChangeMark::default(),
        eligible: f.lessons.iter().copied().collect(),
    };
    relevance.take_pending("m", Some((held, documents))).await;
    if let Some((key, _)) = relevance.query_to_embed(STEP).await {
        relevance.cache_query("m", "m", key, vec![1.0, 0.0]).await;
    }
}

#[tokio::test]
async fn a_lesson_near_a_tool_step_is_given_without_topics_or_a_card() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    near_the_step(&state, &f).await;
    let answer = json!({ key(f.lessons[0]): { "type": "noul", "noul": 0.9 } });
    let reply = json!({ "model": "small-1", "answers": answer, "usage": { "input_tokens": 9 } });
    let server = stub(200, reply).await;
    interactive(&f).await?;
    judged_by(&state, &server)?;
    let session = f.session.to_string();

    let response = post(&state, "tether", &body(&session, edited())).await?;
    let (served, ids, body) = lessons(response).await?;
    assert!(served);
    assert_eq!(ids, [f.lessons[0]]);
    assert_eq!(body["arm"], "mod");
    for left_out in ["topic_catalog", "memory_grammar", "memory_keeper"] {
        assert_eq!(body[left_out], Value::Null);
    }
    let mut again: super::ForPromptRequest = serde_json::from_value(json!({
        "session": session,
        "project": "/srv/project",
        "prompt": "fix the issue",
        "placed_versions": {f.lessons[0].to_string(): body["lessons"][0]["revision"]}
    }))?;
    again.project_id = Some(super::super::supply_calls_tests::PROJECT_ID);
    let snapshot = state.lesson_cache.load_full();
    let found = super::near(
        &state,
        &snapshot,
        &again,
        (STEP, &super::SessionAudience::Operator),
    )
    .await;
    assert!(found.near.is_empty());
    assert_eq!(found.tally.held, 1);

    let choice = chosen_choice(&session, f.lessons[0]);
    assert_eq!(choice.map(|choice| choice.rule), Some(ChosenBy::Step));

    state.tracker.close();
    state.tracker.wait().await;
    let recorded: (String, i32, i32) = sqlx::query_as(
        "SELECT c.route, c.supplied, c.below_floor
           FROM memory.lesson_supply_calls c JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(f.session)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(recorded, ("step".to_owned(), 1, 1));
    Ok(())
}

#[tokio::test]
async fn a_step_from_another_client_or_an_unknown_boundary_gives_nothing_and_no_mark()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    let session = f.session.to_string();
    let mut unknown = edited();
    unknown["boundary"] = json!("pre_tool");
    for (client, tools) in [("mod", edited()), ("tether", unknown)] {
        let mut asked = body(&session, tools);
        asked["prompt"] = json!("make fmt toggle");
        let (served, ids, _) = lessons(post(&state, client, &asked).await?).await?;
        assert_eq!((served, ids), (false, Vec::new()), "{client}");
    }
    Ok(())
}

#[tokio::test]
async fn without_a_reader_a_step_says_off_and_embeds_nothing() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    let session = f.session.to_string();
    let asked = body(&session, edited());
    let (served, ids, _) = lessons(post(&state, "tether", &asked).await?).await?;
    assert_eq!((served, ids), (true, Vec::new()));
    let relevance = state.lesson_cache.load().relevance.clone();
    assert!(relevance.query_to_embed(STEP).await.is_some());
    state.tracker.close();
    state.tracker.wait().await;
    let reason: String = sqlx::query_scalar(
        "SELECT c.reason
           FROM memory.lesson_supply_calls c JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 AND c.route = 'step'",
    )
    .bind(f.session)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(reason, "off");
    Ok(())
}

#[tokio::test]
async fn a_session_whose_project_is_not_known_gets_no_lesson_of_a_project_at_a_step()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    near_the_step(&state, &f).await;
    let answer = json!({ key(f.lessons[0]): { "type": "noul", "noul": 0.9 } });
    let reply = json!({ "model": "small-1", "answers": answer, "usage": { "input_tokens": 9 } });
    let server = stub(200, reply).await;
    interactive(&f).await?;
    judged_by(&state, &server)?;
    sqlx::query(
        "UPDATE sessions.sessions SET project_resolution = 'unresolved', location_uuid = NULL
          WHERE session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    let session = f.session.to_string();
    state.session_places.forget(&session);
    let (served, ids, _) =
        lessons(post(&state, "tether", &body(&session, edited())).await?).await?;
    assert_eq!((served, ids), (true, Vec::new()));
    let asked = server.received_requests().await.unwrap_or_default();
    assert!(
        asked.is_empty(),
        "nothing is asked about another project's lessons"
    );
    Ok(())
}

fn beside_a_worked_example(ids: &[i64]) -> LessonSnapshot {
    let mut snapshot = snapshot(ids, None);
    let lessons = snapshot.by_project.values_mut().flatten();
    for lesson in lessons.filter(|lesson| Some(&lesson.id) == ids.get(1)) {
        lesson.topic = Some("technique:stale-lock".to_owned());
        lesson.text = "Previously, when a migration stalls on a stale lock file, find its owner \
                       with fuser and end that process. Verified by a finished migration. \
                       Limits: one host."
            .to_owned();
    }
    snapshot
}

#[tokio::test]
async fn at_a_step_a_worked_example_and_a_lesson_the_prompt_states_stay_out() -> anyhow::Result<()>
{
    let f = Fixture::shared().await?;
    let state = route_on(&f, beside_a_worked_example(&f.lessons)).await?;
    placed_at(&state, &f, [vec![0.8, 0.6], vec![1.0, 0.0]]).await;
    let answer = json!({ key(f.lessons[0]): { "type": "noul", "noul": 0.9 } });
    let reply = json!({ "model": "small-1", "answers": answer, "usage": { "input_tokens": 9 } });
    let server = stub(200, reply).await;
    interactive(&f).await?;
    judged_by(&state, &server)?;
    let session = f.session.to_string();

    let mut told = body(&session, edited());
    told["prompt"] = json!("Fix the migration. Run make fmt before committing.");
    let (served, ids, _) = lessons(post(&state, "tether", &told).await?).await?;
    assert_eq!((served, ids), (true, Vec::new()));

    let mut stalled = body(&session, edited());
    stalled["prompt"] = json!("the migration stalls on a stale lock file");
    let (served, ids, _) = lessons(post(&state, "tether", &stalled).await?).await?;
    assert_eq!((served, ids), (true, vec![f.lessons[0]]));

    let asked = server.received_requests().await.unwrap_or_default();
    assert_eq!(asked.len(), 1, "nothing was left to ask about at first");
    let question = String::from_utf8_lossy(&asked[0].body);
    assert!(question.contains(&key(f.lessons[0])));
    assert!(!question.contains("fuser"), "{question}");

    state.tracker.close();
    state.tracker.wait().await;
    let counted: (i32, i32) = sqlx::query_as(
        "SELECT c.pool, c.not_injection
           FROM memory.lesson_supply_calls c JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 AND c.supplied = 1",
    )
    .bind(f.session)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(counted, (2, 1));
    Ok(())
}
