use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::supply_calls_tests::{PROJECT_ID, ask, interactive, judged_by, route_on, snapshot};
use super::{ForPromptRequest, Offered, above_floor};
use crate::lesson_delivery::DeliveredLesson;
use crate::lesson_delivery::prompt_context::PromptContext;
use crate::llm::decisions::typed_stub;
use crate::reminders::supply_floor::POINT;
use crate::reminders::supply_floor::let_through::Share;
use crate::reminders::supply_floor::rows_tests::reply_with_situations;
use crate::state::AppState;
use crate::store::persistence::supplied_items::tests::Fixture;

async fn answers(server: &MockServer, prompt: &str, status: u16, body: Value) {
    Mock::given(method("POST"))
        .and(path(typed_stub::PATH))
        .and(body_string_contains(prompt))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn world(server: &MockServer) -> anyhow::Result<(Fixture, AppState)> {
    let f = Fixture::shared().await?;
    let mut lessons = snapshot(&f.lessons, None);
    for lesson in lessons.by_project.values_mut().flatten() {
        lesson.situational = lesson.id == f.lessons[1];
    }
    let state = route_on(&f, lessons).await?;
    judged_by(&state, server)?;
    interactive(&f).await?;
    Ok((f, state))
}

fn chances(f: &Fixture, met: f64) -> Value {
    reply_with_situations(&[(f.lessons[0], 0.9, None), (f.lessons[1], 0.9, Some(met))])
}

#[tokio::test]
async fn prompt_outside_a_lessons_situation_gets_no_lesson() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let (f, state) = world(&server).await?;
    let (outside, inside) = ("make fmt, no toggle", "make fmt, name the toggle");
    answers(&server, outside, 200, chances(&f, 0.1)).await;
    answers(&server, inside, 200, chances(&f, 0.9)).await;
    assert_eq!(ask(&state, f.session, outside).await?, [f.lessons[0]]);
    assert_eq!(ask(&state, f.session, inside).await?, [f.lessons[1]]);
    state.tracker.close();
    state.tracker.wait().await;
    let counted: Vec<(i32, i32, i32)> = sqlx::query_as(
        "SELECT c.not_yet, c.no_answer, c.supplied
           FROM memory.lesson_supply_calls c JOIN sessions.sessions s ON s.id = c.session_id
          WHERE s.session_uuid = $1 ORDER BY c.not_yet DESC",
    )
    .bind(f.session)
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(counted, [(1, 0, 1), (0, 0, 1)]);
    Ok(())
}

async fn kept(state: &AppState, f: &Fixture, prompt: &str) -> anyhow::Result<Vec<i64>> {
    let request: ForPromptRequest = serde_json::from_value(json!({
        "session": f.session.to_string(),
        "project": "/srv/project",
        "prompt": prompt,
    }))?;
    let lessons = state.lesson_cache.load();
    let chosen = lessons
        .for_project(Some(PROJECT_ID))
        .iter()
        .map(|lesson| {
            Offered::Lesson(DeliveredLesson {
                id: lesson.id,
                kind: lesson.kind.clone(),
                text: lesson.text.clone(),
                revision: String::new(),
                rev: 1,
                situational: lesson.situational,
            })
        })
        .collect();
    let earlier = (PromptContext::default(), Share::default());
    let kept = above_floor(state, &request, earlier, chosen).await;
    let (kept, _) = Offered::sorted(kept);
    Ok(kept.rows.iter().map(|lesson| lesson.id).collect())
}

fn set_mode(state: &AppState, mode: &str) {
    let mut settings = (*state.in_force.settings()).clone();
    settings
        .decisions_point_modes
        .insert(POINT.to_owned(), mode.to_owned());
    state.in_force.set_settings(settings);
}

#[tokio::test]
async fn situation_lesson_waits_for_an_answer_on_the_client_route() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let (f, state) = world(&server).await?;
    answers(&server, "failing prompt", 500, json!({})).await;
    answers(&server, "prompt", 200, chances(&f, 0.9)).await;
    let (plain, both) = (vec![f.lessons[0]], f.lessons[..2].to_vec());

    set_mode(&state, "off");
    assert_eq!(kept(&state, &f, "second prompt").await?, plain, "off");
    set_mode(&state, "shadow");
    assert_eq!(kept(&state, &f, "third prompt").await?, plain, "shadow");
    set_mode(&state, "on");
    assert_eq!(kept(&state, &f, "failing prompt").await?, plain, "failed");
    assert_eq!(kept(&state, &f, "fifth prompt").await?, both);
    Ok(())
}
