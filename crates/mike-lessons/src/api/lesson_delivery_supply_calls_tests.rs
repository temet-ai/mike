use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use super::{ForPromptRequest, deadline::typed};
use crate::config::ProxyConfig;
use crate::lesson_cache::selection_model::{Cut, Cuts, INPUTS, Priors};
use crate::lesson_cache::{
    ActiveSelection, InjectableLesson, LessonRoute, LessonSnapshot, SelectionModel,
};
use crate::llm::decisions::typed_stub;
use crate::reminders::supply_floor;
use crate::reminders::supply_floor::rows_tests::{reply, stub};
use crate::session_state::SessionKind;
use crate::session_state::actors::{SessionView, calls};
use crate::state::AppState;
use crate::state_store::{Primed, prime_session, session_memos};
use crate::store::persistence::supplied_items::tests::Fixture;

pub(super) const PROJECT_ID: i64 = 7;

#[derive(sqlx::FromRow)]
struct Row {
    reason: String,
    supplied: i32,
    own: i32,
    held: i32,
    below_floor: i32,
    jev_held: i32,
    best_score: Option<f32>,
    floor: Option<f32>,
    unlikely: i32,
    best_probability: Option<f32>,
}

pub(super) fn snapshot(ids: &[i64], recorder: Option<Uuid>) -> LessonSnapshot {
    let texts = [
        "run make fmt before committing",
        "name the toggle by what it does",
    ];
    let lessons = ids
        .iter()
        .zip(texts)
        .map(|(id, text)| InjectableLesson {
            id: *id,
            kind: "correction".to_owned(),
            text: text.to_owned(),
            topic: None,
            agent_id: None,
            revision: 1,
            route: LessonRoute::Injection,
            source_session: recorder.map(|session| session.to_string()),
            audience: Some(crate::lesson_cache::LessonAudience::Any),
            situational: false,
        })
        .collect();
    LessonSnapshot {
        by_project: HashMap::from([(PROJECT_ID, lessons)]),
        ..Default::default()
    }
}

const LET_THROUGH: &str = "decision_labels.let_through_percent";

pub(super) async fn route_on(f: &Fixture, snapshot: LessonSnapshot) -> anyhow::Result<AppState> {
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let fresh = f._db.persist().await?;
    state.persist = Some(fresh.clone());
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
    state.in_force.set_shared_for_tests(LET_THROUGH, json!(0));
    session_memos().install_relevance(state.lesson_cache.load().relevance.clone());
    session_memos().install_source(Arc::new(fresh));
    state.session_places.set(f.session.to_string(), PROJECT_ID);
    let primed = prime_session(&f.session.to_string(), std::time::Duration::from_secs(5)).await;
    anyhow::ensure!(primed == Primed::Loaded, "session state did not load");
    Ok(state)
}

pub(super) async fn ask(state: &AppState, session: Uuid, prompt: &str) -> anyhow::Result<Vec<i64>> {
    let request = Json(ForPromptRequest {
        session: session.to_string(),
        project: "/srv/project".to_owned(),
        prompt: prompt.to_owned(),
        held: Vec::new(),
        held_versions: None,
        placed_versions: None,
        _refresh: false,
        cwd: None,
        card: false,
        tool_context: None,
        model: serde_json::Value::Null,
        project_id: None,
    });
    let answer = typed(State(state.clone()), request)
        .await
        .map_err(|status| anyhow::anyhow!("route answered {status}"))?;
    Ok(answer.lessons.iter().map(|lesson| lesson.id).collect())
}

async fn recorded(state: &AppState, f: &Fixture) -> anyhow::Result<Row> {
    state.tracker.close();
    state.tracker.wait().await;
    let row: Option<Row> = sqlx::query_as(
        "SELECT c.reason, c.supplied, c.own, c.held, c.below_floor, c.jev_held,
                c.best_score, c.floor, c.unlikely, c.best_probability
           FROM memory.lesson_supply_calls c
           JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 AND c.route = 'mod'
          ORDER BY c.id DESC LIMIT 1",
    )
    .bind(f.session)
    .fetch_optional(f.handle.pool())
    .await?;
    row.ok_or_else(|| anyhow::anyhow!("no lesson_supply_calls row for the session"))
}

#[tokio::test]
async fn lesson_supply_calls_below_floor_records_best_score_and_floor() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    let given = ask(&state, f.session, "rotate the kubernetes certificates").await?;
    assert!(given.is_empty(), "nothing matches the prompt: {given:?}");
    let row = recorded(&state, &f).await?;
    assert_eq!(row.reason, "below_floor");
    assert_eq!(row.supplied, 0);
    assert_eq!(row.below_floor, 2);
    assert_eq!(row.best_score, Some(0.0));
    assert_eq!(row.floor, Some(0.05));
    Ok(())
}

#[tokio::test]
async fn lesson_supply_calls_held_when_the_session_holds_every_lesson() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    let held: Vec<(i64, i32)> = f.lessons.iter().map(|id| (*id, 1)).collect();
    state
        .lesson_cache
        .load()
        .relevance
        .holdings()
        .hold(&f.session.to_string(), &held);
    assert!(ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!(row.reason, "held");
    assert_eq!(row.held, 2);
    Ok(())
}

#[tokio::test]
async fn lesson_supply_calls_own_when_the_session_recorded_every_lesson() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, Some(f.session))).await?;
    assert!(ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!(row.reason, "own");
    assert_eq!(row.own, 2);
    Ok(())
}

#[tokio::test]
async fn lesson_supply_calls_supplied_when_a_lesson_matches() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    assert!(!ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!(row.reason, "supplied");
    assert!(row.supplied > 0);
    assert_eq!(row.jev_held, 0);
    Ok(())
}

#[tokio::test]
async fn lesson_supply_calls_unlikely_records_best_probability() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    let relevance = state.lesson_cache.load().relevance.clone();
    let hold_all = Cut {
        hold_below: Some(0.99),
        keep: None,
    };
    relevance.replace_provable(f.lessons.iter().copied().collect());
    relevance.replace_model(Some(ActiveSelection {
        fit_id: 7,
        learnt_until: chrono::DateTime::UNIX_EPOCH,
        model: SelectionModel::new(
            vec![0.0; INPUTS],
            Some(vec![0.0; INPUTS]),
            Priors::EVEN,
            Cuts {
                warm: hold_all,
                cold: hold_all,
            },
        ),
    }));
    assert!(ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!((row.reason.as_str(), row.supplied), ("unlikely", 0));
    assert_eq!(row.unlikely, 2);
    assert!(
        row.best_probability
            .is_some_and(|best| best > 0.0 && best < 0.99)
    );
    Ok(())
}

pub(super) async fn interactive(f: &Fixture) -> anyhow::Result<()> {
    let id: i64 = sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
        .bind(f.session)
        .fetch_one(f.handle.pool())
        .await?;
    calls::remember([SessionView {
        session_uuid: Some(f.session),
        kind: Some(SessionKind::Interactive),
        last_active_at: Some(Utc::now()),
        calls_24h: 0,
        ..SessionView::unknown(id)
    }]);
    Ok(())
}

pub(super) fn judged_by(state: &AppState, server: &wiremock::MockServer) -> anyhow::Result<()> {
    state
        .in_force
        .update_settings(|settings| typed_stub::answer_from(settings, &server.uri()));
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.decisions = true;
    state.in_force.set_toggles(toggles);
    anyhow::ensure!(
        state.decider(supply_floor::POINT).is_some(),
        "the lesson_supply decider is not built"
    );
    Ok(())
}

#[tokio::test]
async fn a_held_lesson_goes_out_when_the_let_through_share_picks_it() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let chances: Vec<(i64, f64)> = f.lessons.iter().map(|id| (*id, 0.1)).collect();
    let server = stub(200, reply(&chances)).await;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    state.in_force.set_shared_for_tests(LET_THROUGH, json!(100));
    judged_by(&state, &server)?;
    interactive(&f).await?;
    assert!(!ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!((row.reason.as_str(), row.jev_held), ("supplied", 0));
    Ok(())
}

#[tokio::test]
async fn lesson_supply_calls_jev_held_when_the_decider_holds_every_lesson() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let chances: Vec<(i64, f64)> = f.lessons.iter().map(|id| (*id, 0.1)).collect();
    let server = stub(200, reply(&chances)).await;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    judged_by(&state, &server)?;
    interactive(&f).await?;
    assert!(ask(&state, f.session, "make fmt toggle").await?.is_empty());
    let row = recorded(&state, &f).await?;
    assert_eq!(row.reason, "jev_held");
    assert!(row.jev_held >= 1, "jev held {}", row.jev_held);
    assert_eq!(row.supplied, 0);
    Ok(())
}
