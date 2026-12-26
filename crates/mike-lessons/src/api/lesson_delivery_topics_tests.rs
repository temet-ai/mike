use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde_json::json;

use super::supply_calls_tests::{PROJECT_ID, interactive, judged_by, route_on, snapshot};
use super::{ForPromptRequest, let_through_share, post_for_prompt};
use crate::lesson_cache::{LessonSnapshot, SessionAudience};
use crate::reminders::supply_floor::let_through::Share;
use crate::reminders::supply_floor::rows_tests::{
    asked_bodies, reply, reply_with_situations, stub,
};
use crate::reminders::supply_floor::{background, decided};
use crate::session_state::actors::{SessionView, calls};
use crate::session_state::{Launcher, SessionKind};
use crate::state::AppState;
use crate::store::persistence::supplied_items::tests::Fixture;

const TOPIC: &str = "toggles";

fn one_lesson_and_one_topic(f: &Fixture) -> LessonSnapshot {
    let mut lessons = snapshot(&f.lessons, None);
    for lesson in lessons.by_project.values_mut().flatten() {
        if lesson.id == f.lessons[1] {
            lesson.topic = Some(TOPIC.to_owned());
        }
    }
    lessons.topic_withheld = Arc::new(HashSet::from([f.lessons[1]]));
    lessons
}

async fn world(f: &Fixture, server: &wiremock::MockServer) -> anyhow::Result<AppState> {
    let state = route_on(f, one_lesson_and_one_topic(f)).await?;
    judged_by(&state, server)?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.recall_injector = true;
    state.in_force.set_toggles(toggles);
    interactive(f).await?;
    Ok(state)
}

async fn given(state: &AppState, f: &Fixture) -> anyhow::Result<(Vec<i64>, usize)> {
    given_for(state, f, "make fmt toggle").await
}

async fn given_for(
    state: &AppState,
    f: &Fixture,
    prompt: &str,
) -> anyhow::Result<(Vec<i64>, usize)> {
    let request: ForPromptRequest = serde_json::from_value(json!({
        "session": f.session.to_string(),
        "project": "/srv/project",
        "prompt": prompt,
        "card": false,
    }))?;
    let answer = post_for_prompt(State(state.clone()), Json(request))
        .await
        .map_err(|status| anyhow::anyhow!("route answered {status}"))?;
    let lessons = answer.lessons.iter().map(|lesson| lesson.id).collect();
    Ok((lessons, answer.memory_topics.len()))
}

async fn topics_answered(f: &Fixture) {
    let session = f.session.to_string();
    background::wait_for(&session, decided::context_of(&session)).await;
}

#[tokio::test]
async fn topic_lines_are_asked_about_behind_the_prompt_and_go_out_with_a_later_one()
-> anyhow::Result<()> {
    for (fits, topics) in [(0.9, 1), (0.1, 0)] {
        let f = Fixture::shared().await?;
        let server = stub(200, reply(&[(f.lessons[0], 0.9), (f.lessons[1], fits)])).await;
        let state = world(&f, &server).await?;
        let share = "decision_labels.let_through_percent";
        state.in_force.set_shared_for_tests(share, json!(100));
        assert_eq!(given(&state, &f).await?, (vec![f.lessons[0]], 0));
        topics_answered(&f).await;
        let asked = asked_bodies(&server).await;
        let keys = f.lessons[..2].iter().map(|id| format!("\"lesson_{id}\""));
        let in_calls: Vec<Vec<bool>> = keys
            .map(|key| asked.iter().map(|body| body.contains(&key)).collect())
            .collect();
        assert_eq!(in_calls, [[true, false], [false, true]], "two calls");
        assert_eq!(given_for(&state, &f, "name the toggle").await?.1, topics);
        assert_eq!(asked_bodies(&server).await.len(), 2, "asked once");
    }
    Ok(())
}

#[tokio::test]
async fn topic_of_a_lesson_with_a_situation_goes_out_once_the_situation_has_come_up()
-> anyhow::Result<()> {
    for (met, topics) in [(0.9, 1), (0.1, 0)] {
        let f = Fixture::shared().await?;
        let answer = reply_with_situations(&[(f.lessons[1], 0.9, Some(met))]);
        let server = stub(200, answer).await;
        let state = world(&f, &server).await?;
        let mut lessons = one_lesson_and_one_topic(&f);
        for lesson in lessons.by_project.values_mut().flatten() {
            lesson.situational = lesson.id == f.lessons[1];
        }
        state.lesson_cache.store(Arc::new(lessons));
        assert_eq!(given_for(&state, &f, "name the toggle").await?.1, 0);
        topics_answered(&f).await;
        let next = "now name that toggle";
        assert_eq!(given_for(&state, &f, next).await?.1, topics);
    }
    Ok(())
}

#[tokio::test]
async fn topic_line_stays_out_when_the_model_does_not_answer() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let server = stub(500, json!({})).await;
    let state = world(&f, &server).await?;
    assert_eq!(given(&state, &f).await?, (vec![f.lessons[0]], 0));
    topics_answered(&f).await;
    assert_eq!(given_for(&state, &f, "name the toggle").await?.1, 0);
    Ok(())
}

#[tokio::test]
async fn topic_line_stays_out_beside_a_newer_lesson_with_the_same_rule() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let server = stub(200, reply(&[(f.lessons[0], 0.9), (f.lessons[1], 0.9)])).await;
    let state = world(&f, &server).await?;
    assert_eq!(
        given_for(&state, &f, "name the toggle").await?,
        (Vec::new(), 0)
    );
    topics_answered(&f).await;
    let mut lessons = one_lesson_and_one_topic(&f);
    lessons.repeats = Arc::new(HashMap::from([(
        f.lessons[1],
        HashSet::from([f.lessons[0]]),
    )]));
    assert_eq!(lessons.for_project(Some(PROJECT_ID)).len(), 2);
    state.lesson_cache.store(Arc::new(lessons));
    assert_eq!(given(&state, &f).await?, (vec![f.lessons[0]], 0));
    Ok(())
}

#[tokio::test]
async fn sessions_a_program_runs_have_their_own_share_and_the_operators_do_not()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let state = route_on(&f, snapshot(&f.lessons, None)).await?;
    for (key, percent) in [
        ("let_through_percent", 4),
        ("let_through_percent_programs", 9),
    ] {
        let key = format!("decision_labels.{key}");
        state.in_force.set_shared_for_tests(&key, json!(percent));
    }
    let id: i64 = sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
        .bind(f.session)
        .fetch_one(f.handle.pool())
        .await?;
    let share_of = |kind, launcher| {
        calls::remember([SessionView {
            session_uuid: Some(f.session),
            kind: Some(kind),
            launcher,
            ..SessionView::unknown(id)
        }]);
        let audience = SessionAudience::Operator;
        let_through_share(&state, &f.session.to_string(), &audience)
    };
    let own = Share::percent(4);
    let launched = Share::percent(9).in_any_situation();
    let interactive = SessionKind::Interactive;
    assert_eq!(share_of(interactive, Some(Launcher::Person)), own);
    assert_eq!(share_of(interactive, None), own);
    let spawned = share_of(interactive, Some(Launcher::MikeSpawn));
    assert_eq!(spawned, own, "the operator works in sessions he spawns");
    assert_eq!(share_of(interactive, Some(Launcher::TemetHerdr)), own);
    assert_eq!(share_of(interactive, Some(Launcher::MikeJob)), launched);
    let seat = share_of(SessionKind::FleetSeat, Some(Launcher::MikeFleet));
    assert_eq!(seat, launched);
    let print = share_of(SessionKind::Print, Some(Launcher::OtherProgram));
    assert_eq!(print, own, "no verdict is written for a print session");
    let seat = SessionAudience::FleetSeat { ruled: Vec::new() };
    let unseen = uuid::Uuid::new_v4().to_string();
    assert_eq!(let_through_share(&state, &unseen, &seat), launched);
    Ok(())
}
