use std::collections::HashMap;

use super::supply_calls_tests::{PROJECT_ID, ask, route_on};
use crate::lesson_cache::{InjectableLesson, LessonAudience, LessonRoute, LessonSnapshot};
use crate::session_state::actors::calls;
use crate::state::AppState;
use crate::store::persistence::supplied_items::tests::Fixture;

const PROMPT: &str = "rebase branch push";

fn snapshot(ids: [i64; 3]) -> LessonSnapshot {
    let audiences = [
        Some(LessonAudience::Operator),
        Some(LessonAudience::Any),
        None,
    ];
    let texts = [
        "rebase branch push: tell Dawid first",
        "rebase branch push: onto main always",
        "rebase branch push: after checks pass",
    ];
    let lessons = ids
        .into_iter()
        .zip(audiences)
        .zip(texts)
        .map(|((id, audience), text)| InjectableLesson {
            id,
            kind: "correction".to_owned(),
            text: text.to_owned(),
            topic: None,
            agent_id: None,
            revision: 1,
            route: LessonRoute::Injection,
            source_session: None,
            audience,
        })
        .collect();
    LessonSnapshot {
        by_project: HashMap::from([(PROJECT_ID, lessons)]),
        ..Default::default()
    }
}

async fn set_kind(f: &Fixture, kind: &str, rule: &str) -> anyhow::Result<()> {
    let id: i64 = sqlx::query_scalar(
        "UPDATE sessions.sessions SET kind = $2, kind_rule = $3
          WHERE session_uuid = $1 RETURNING id",
    )
    .bind(f.session)
    .bind(kind)
    .bind(rule)
    .fetch_one(f.handle.pool())
    .await?;
    calls::forget(id);
    Ok(())
}

async fn given(state: &AppState, f: &Fixture) -> anyhow::Result<Vec<i64>> {
    let mut ids = ask(state, f.session, PROMPT).await?;
    state.tracker.close();
    state.tracker.wait().await;
    state.tracker.reopen();
    state
        .lesson_cache
        .load()
        .relevance
        .holdings()
        .forget(&f.session.to_string());
    ids.sort_unstable();
    Ok(ids)
}

#[tokio::test]
async fn for_prompt_withholds_operator_lessons_from_stage_sessions() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let third = f.lessons[1] + 1000;
    let ids = [f.lessons[0], f.lessons[1], third];
    let state = route_on(&f, snapshot(ids)).await?;

    set_kind(&f, "stage", "stage_cwd").await?;
    assert_eq!(
        given(&state, &f).await?,
        vec![f.lessons[1]],
        "a stage session gets only the any-audience lesson"
    );

    set_kind(&f, "interactive", "entrypoint_cli").await?;
    let mut all = ids.to_vec();
    all.sort_unstable();
    assert_eq!(
        given(&state, &f).await?,
        all,
        "an interactive session gets operator, any and undecided lessons"
    );
    Ok(())
}
