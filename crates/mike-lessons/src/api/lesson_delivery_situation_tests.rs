use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::supply_calls_tests::{PROJECT_ID, ask, route_on, snapshot};
use crate::lesson_cache::{Ask, SessionAudience};
use crate::lesson_worker::relevance::refresh;
use crate::state::AppState;
use crate::store::persistence::lessons::situation_test_fixture::axis;
use crate::store::persistence::supplied_items::tests::Fixture;

const MODEL: &str = "m";
const PROMPT: &str = "make fmt toggle";

async fn embedder_answering_axis_zero() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/embeddings"))
        .respond_with(|request: &Request| {
            let asked = request
                .body_json::<Value>()
                .ok()
                .and_then(|body| body["input"].as_array().map(Vec::len))
                .unwrap_or(1);
            let vectors = vec![json!({"embedding": axis(0)}); asked];
            ResponseTemplate::new(200).set_body_json(json!({"data": vectors}))
        })
        .mount(&server)
        .await;
    server
}

async fn earlier_turns_and_history(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.semantic_embedders
                (embedder_key, model, dim, chunk_max_chars, prefix_version, urls_seen,
                 canary_version, canary_vectors, status)
         VALUES ('m|768', $1, 768, 1024, 'doc-prefix-v1', '{}', 'v1', '{}'::jsonb, 'current')",
    )
    .bind(MODEL)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.semantic_items
                (kind, session_id, operator_turn_id, project_id, source_ref, text, text_chars,
                 embedding, embedder_key, vector_source, builder_version, effective_at)
         SELECT 'turn_prompt', t.session_id, t.id, t.project_id,
                'memory.operator_turns:' || t.id, 'fix it', 6, $1::real[]::vector,
                'm|768', 'embedded', 'test', t.created_at
           FROM memory.operator_turns t",
    )
    .bind(axis(1))
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "WITH basis AS (
             INSERT INTO memory.lesson_receipt_basis (known_at, exclusions_known) VALUES (now(), '{}'))
         INSERT INTO memory.lesson_receipt_records
                (lesson_id, judged, applicable, told, used, embedding_model, applied_mean, applied_n,
                 beside_mean, beside_n, known_at, lesson_revision)
         VALUES ($1, 6, 2, 2, 2, $2, $3::real[]::vector, 2, $4::real[]::vector, 4, now(), 1)",
    )
    .bind(f.lessons[0])
    .bind(MODEL)
    .bind(axis(0))
    .bind(axis(1))
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn refreshed(state: &AppState, f: &Fixture) {
    let lessons = state.lesson_cache.load();
    refresh(
        &lessons.relevance,
        &state.embedding_service,
        &f.handle,
        &lessons,
    )
    .await;
}

async fn world(server: &MockServer) -> anyhow::Result<(Fixture, AppState)> {
    let f = Fixture::boot().await?;
    earlier_turns_and_history(&f).await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    for (key, value) in [
        ("embedding.url", json!(server.uri())),
        ("embedding.model", json!(MODEL)),
        ("embedding.enabled", json!(true)),
    ] {
        state.embedding_service.apply_setting(key, &value);
    }
    anyhow::ensure!(state.embedding_service.is_available(), "embedder is off");
    refreshed(&state, &f).await;
    Ok((f, state))
}

async fn supply_counts(f: &Fixture, state: &AppState) -> anyhow::Result<(i32, i32, String)> {
    state.tracker.close();
    state.tracker.wait().await;
    Ok(sqlx::query_as(
        "SELECT situation_held, supplied, reason FROM memory.lesson_supply_calls
          WHERE route = 'mod' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(f.handle.pool())
    .await?)
}

fn held_and_chosen(state: &AppState, session: &str, query: &str) -> (usize, usize) {
    let lessons = state.lesson_cache.load();
    let candidates: Vec<_> = lessons.for_project(Some(PROJECT_ID)).iter().collect();
    let ask = Ask {
        session,
        query,
        limit: 5,
        audience: SessionAudience::Operator,
        topic_only: None,
        program: false,
    };
    let selection = lessons.relevance.select_counted(&candidates, ask);
    (selection.situation_held, selection.chosen.len())
}

#[tokio::test]
async fn for_prompt_with_situation_history_holds_back_lesson_nearer_not_used_mean()
-> anyhow::Result<()> {
    let server = embedder_answering_axis_zero().await;
    let (f, state) = world(&server).await?;
    let given = ask(&state, f.session, PROMPT).await?;
    assert_eq!(given, vec![f.lessons[1]]);
    assert_eq!(
        supply_counts(&f, &state).await?,
        (1, 1, "supplied".to_owned())
    );

    let (session, next) = (f.session.to_string(), "fmt make toggle");
    let relevance = &state.lesson_cache.load().relevance;
    relevance.want_state(&session, next, next);
    assert_eq!(
        held_and_chosen(&state, &session, next),
        (0, 1),
        "a proxy request ranks by text until the worker embeds its state"
    );
    refreshed(&state, &f).await;
    assert_eq!(held_and_chosen(&state, &session, next), (1, 0));
    Ok(())
}
