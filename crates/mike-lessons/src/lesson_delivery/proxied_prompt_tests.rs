use std::collections::HashMap;
use std::sync::Arc;

use uuid::Uuid;

use super::context;
use crate::config::ProxyConfig;
use crate::lesson_cache::{InjectableLesson, LessonRoute, LessonSnapshot};
use crate::state::AppState;
use crate::state::lesson_hooks::PromptAsk;
use crate::store::models::RequestId;

const PROJECT_ID: i64 = 7;

async fn state_with(lessons: &[i64], delivers: bool) -> anyhow::Result<AppState> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.mod_lesson_delivery = delivers;
    toggles.recall_injector = false;
    state.in_force.set_toggles(toggles);
    crate::features_settings::register();
    state
        .in_force
        .set_settings(crate::settings::apply_db_rows_to_overlay(
            [(
                "reminders.inject_lessons".to_owned(),
                serde_json::json!(true),
            )]
            .into_iter()
            .collect(),
        ));
    let texts = ["run make fmt before committing", "pin the browser version"];
    let known = lessons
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
            source_session: None,
            audience: Some(crate::lesson_cache::LessonAudience::Any),
            situational: false,
        })
        .collect();
    state.lesson_cache.store(Arc::new(LessonSnapshot {
        by_project: HashMap::from([(PROJECT_ID, known)]),
        ..Default::default()
    }));
    Ok(state)
}

fn ask(session: Uuid, held: Vec<i64>) -> PromptAsk<'static> {
    PromptAsk {
        session,
        cwd: "/work/app",
        prompt: "run make fmt before committing the browser version",
        last_answer: None,
        held,
        request_id: RequestId::fallback(),
    }
}

#[tokio::test]
async fn a_proxied_prompt_gets_its_lessons_once() -> anyhow::Result<()> {
    let state = state_with(&[1, 2], true).await?;
    let session = Uuid::new_v4();
    state.session_places.set(session.to_string(), PROJECT_ID);
    let Some(first) = context(&state, ask(session, Vec::new())).await else {
        anyhow::bail!("the first prompt gets lessons");
    };
    assert!(!first.lessons.is_empty());
    assert!(first.text.contains("run make fmt before committing"));
    assert!(first.topics.is_empty());
    let again = context(&state, ask(session, first.lessons.clone())).await;
    let repeated: Vec<i64> = again
        .into_iter()
        .flat_map(|again| again.lessons)
        .filter(|lesson| first.lessons.contains(lesson))
        .collect();
    assert_eq!(repeated, Vec::<i64>::new());
    Ok(())
}

#[tokio::test]
async fn a_proxied_prompt_gets_nothing_with_lesson_delivery_off() -> anyhow::Result<()> {
    let state = state_with(&[1, 2], false).await?;
    let session = Uuid::new_v4();
    state.session_places.set(session.to_string(), PROJECT_ID);
    assert_eq!(context(&state, ask(session, Vec::new())).await, None);
    Ok(())
}
