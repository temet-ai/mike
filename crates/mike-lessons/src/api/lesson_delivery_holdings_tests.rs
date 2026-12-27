use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use super::{ForPromptRequest, deadline::typed};
use crate::config::ProxyConfig;
use crate::lesson_cache::{InjectableLesson, LessonRoute, LessonSnapshot};
use crate::state::AppState;
use crate::state_store::{Primed, prime_session, session_memos};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::supplied_items::tests::Fixture;
use mike_base::session_state::contexts::{ContextCause, ContextRow};
use mike_base::session_state::current;

const PROJECT_ID: i64 = 7;

fn snapshot(ids: [i64; 2]) -> LessonSnapshot {
    let lesson = |id: i64, text: &str| InjectableLesson {
        id,
        kind: "correction".to_owned(),
        text: text.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: LessonRoute::Injection,
        source_session: None,
        audience: Some(crate::lesson_cache::LessonAudience::Any),
        situational: false,
    };
    LessonSnapshot {
        by_project: HashMap::from([(
            PROJECT_ID,
            vec![
                lesson(ids[0], "run make fmt before committing"),
                lesson(ids[1], "name the toggle by what it does"),
                lesson(-1, "read the migration ledger first"),
                lesson(-2, "pin the browser version"),
                lesson(-3, "quote paths that hold spaces"),
            ],
        )]),
        ..Default::default()
    }
}

async fn lessons_on(snapshot: LessonSnapshot) -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.mod_lesson_delivery = true;
    toggles.recall_injector = false;
    state.in_force.set_toggles(toggles);
    state.lesson_cache.store(Arc::new(snapshot));
    crate::features_settings::register();
    state
        .in_force
        .set_settings(crate::settings::apply_db_rows_to_overlay(
            [("reminders.inject_lessons".to_owned(), json!(true))]
                .into_iter()
                .collect(),
        ));
    Ok(state)
}

fn request(session: Uuid, held: &[(i64, String)], refresh: bool) -> Json<ForPromptRequest> {
    Json(ForPromptRequest {
        session: session.to_string(),
        project: "/srv/project".to_owned(),
        prompt: "run make fmt, then name the toggle by what it does".to_owned(),
        held: Vec::new(),
        held_versions: Some(held.iter().cloned().collect()),
        placed_versions: None,
        _refresh: refresh,
        cwd: None,
        card: false,
        tool_context: None,
        model: serde_json::Value::Null,
        project_id: None,
    })
}

async fn offered(
    state: &AppState,
    request: Json<ForPromptRequest>,
) -> anyhow::Result<Vec<(i64, String)>> {
    let answer = typed(State(state.clone()), request)
        .await
        .map_err(|status| anyhow::anyhow!("route answered {status}"))?;
    let mut lessons: Vec<(i64, String)> = answer
        .lessons
        .iter()
        .map(|lesson| (lesson.id, lesson.revision.clone()))
        .collect();
    lessons.sort();
    Ok(lessons)
}

fn ids(lessons: &[(i64, String)]) -> Vec<i64> {
    lessons.iter().map(|(id, _)| *id).collect()
}

fn compaction_now(session: Uuid) {
    current::remember(
        &session.to_string(),
        ContextRow {
            id: 77,
            began_at: Utc::now() + Duration::seconds(1),
            cause: ContextCause::Compacted,
            summary_sha256: None,
        },
    );
}

async fn session_in_project(state: &AppState) -> Uuid {
    let session = Uuid::new_v4();
    state.session_places.set(session.to_string(), PROJECT_ID);
    session
}

#[tokio::test]
async fn offered_lesson_not_held_until_client_lists_it() -> anyhow::Result<()> {
    let state = lessons_on(snapshot([1, 2])).await?;
    let session = session_in_project(&state).await;
    let first = offered(&state, request(session, &[], false)).await?;
    assert_eq!(ids(&first), [1, 2]);
    let again = offered(&state, request(session, &[], false)).await?;
    assert_eq!(
        ids(&again),
        [1, 2],
        "an answer the client did not place is offered again"
    );
    let placed = offered(&state, request(session, &first[..1], false)).await?;
    assert_eq!(ids(&placed), [2]);
    let holdings = state.lesson_cache.load();
    assert!(
        holdings
            .relevance
            .holdings()
            .holds(&session.to_string(), 1, 1)
    );
    assert!(
        !holdings
            .relevance
            .holdings()
            .holds(&session.to_string(), 2, 1)
    );
    Ok(())
}

#[tokio::test]
async fn proxy_placed_lesson_not_offered_to_client_in_same_context() -> anyhow::Result<()> {
    let state = lessons_on(snapshot([1, 2])).await?;
    let session = session_in_project(&state).await;
    state
        .lesson_cache
        .load()
        .relevance
        .holdings()
        .hold(&session.to_string(), &[(1, 1)]);
    let switched = offered(&state, request(session, &[], false)).await?;
    assert_eq!(ids(&switched), [2]);
    compaction_now(session);
    let after = offered(&state, request(session, &[], false)).await?;
    assert_eq!(ids(&after), [1, 2]);

    // Compaction clears the current context. The same client can still
    // decline a revision it placed earlier without claiming a fresh supply.
    let placed = serde_json::from_value(json!({
        "session": session,
        "project": "/srv/project",
        "prompt": "run make fmt, then name the toggle by what it does",
        "card": false,
        "placed_versions": {"1": after[0].1, "2": "obsolete"}
    }))?;
    assert_eq!(ids(&offered(&state, Json(placed)).await?), [2]);
    let key = session.to_string();
    assert!(
        !state
            .lesson_cache
            .load()
            .relevance
            .holdings()
            .holds(&key, 1, 1)
    );
    assert_eq!(super::supply_hold::supplies(&key).lesson_supplies(1), None);
    Ok(())
}

#[tokio::test]
async fn refresh_flag_changes_no_holding() -> anyhow::Result<()> {
    let state = lessons_on(snapshot([1, 2])).await?;
    let session = session_in_project(&state).await;
    let first = offered(&state, request(session, &[], false)).await?;
    let refreshed = offered(&state, request(session, &first[..1], true)).await?;
    assert_eq!(ids(&refreshed), [2]);
    let snapshot = state.lesson_cache.load();
    assert!(
        snapshot
            .relevance
            .holdings()
            .holds(&session.to_string(), 1, 1)
    );
    let next = offered(&state, request(session, &[], true)).await?;
    assert_eq!(
        ids(&next),
        [2],
        "a refresh forgets nothing the client placed"
    );
    Ok(())
}

#[tokio::test]
async fn for_prompt_reads_holdings_after_fresh_handle() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let [first, second] = [f.lessons[0], f.lessons[1]];
    f.handle
        .lessons()
        .record_lesson_holdings(&f.session.to_string(), "mod", &[(first, 1)], None)
        .await?;
    let fresh = f._db.persist().await?;
    let mut state = lessons_on(snapshot([first, second])).await?;
    state.persist = Some(fresh.clone());
    session_memos().install_relevance(state.lesson_cache.load().relevance.clone());
    session_memos().install_source(Arc::new(fresh));
    state.session_places.set(f.session.to_string(), PROJECT_ID);
    let primed = prime_session(&f.session.to_string(), std::time::Duration::from_secs(5)).await;
    assert_eq!(primed, Primed::Loaded);
    let before = offered(&state, request(f.session, &[], false)).await?;
    assert_eq!(
        ids(&before),
        [second],
        "the held lesson is read from the database"
    );
    sqlx::query(
        "INSERT INTO state.session_contexts (session_id, began_at, cause, reported_by)
         SELECT id, clock_timestamp(), 'compacted', 'proxy'
           FROM sessions.sessions WHERE session_uuid = $1",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    let mut after = offered(&state, request(f.session, &[], false)).await?;
    for _ in 0..40 {
        if ids(&after) == [first, second] {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        after = offered(&state, request(f.session, &[], false)).await?;
    }
    assert_eq!(
        ids(&after),
        [first, second],
        "the route reads the current context on each call"
    );
    Ok(())
}

#[tokio::test]
async fn for_prompt_container_folder_body_uses_the_session_project() -> anyhow::Result<()> {
    let state = lessons_on(snapshot([1, 2])).await?;
    let session = session_in_project(&state).await;
    let Json(mut container) = request(session, &[], false);
    container.project = "/mnt/data/projects".to_owned();
    let offered_ids = ids(&offered(&state, Json(container)).await?);
    assert_eq!(offered_ids, [1, 2]);
    assert!(crate::client_stages::serves(
        &session.to_string(),
        crate::client_stages::LESSONS
    ));
    Ok(())
}
