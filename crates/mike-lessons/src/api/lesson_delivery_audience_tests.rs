use std::collections::HashMap;

use super::supply_calls_tests::{PROJECT_ID, ask, route_on};
use crate::lesson_cache::{
    InjectableLesson, LessonAudience, LessonRoute, LessonSnapshot, supply_hold,
};
use crate::session_state::actors::{self, calls};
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
            situational: false,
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

async fn read_view(f: &Fixture) -> anyhow::Result<()> {
    let id = f
        .handle
        .session_row_id(f.session)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the session has no row"))?;
    let views = actors::views_for(&f.handle, &[id]).await;
    anyhow::ensure!(views.contains_key(&id), "the session's view was not read");
    Ok(())
}

async fn given(state: &AppState, f: &Fixture) -> anyhow::Result<Vec<i64>> {
    read_view(f).await?;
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
    supply_hold::forget_lessons(&f.session.to_string());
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

async fn set_launcher(f: &Fixture, launcher: &str, role: &str) -> anyhow::Result<()> {
    let id: i64 = sqlx::query_scalar(
        "UPDATE sessions.sessions
            SET launcher = $2, launcher_rule = 'temet_cwd',
                launched_for = jsonb_build_object('stage', 'review', 'role', $3::text)
          WHERE session_uuid = $1 RETURNING id",
    )
    .bind(f.session)
    .bind(launcher)
    .bind(role)
    .fetch_one(f.handle.pool())
    .await?;
    calls::forget(id);
    Ok(())
}

#[tokio::test]
async fn for_prompt_gives_a_stage_role_lesson_only_to_that_stage() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let mut snapshot = snapshot([f.lessons[0], f.lessons[1], f.lessons[1] + 1000]);
    if let Some(lessons) = snapshot.by_project.get_mut(&PROJECT_ID) {
        lessons.truncate(1);
        lessons[0].audience = Some(LessonAudience::StageRole("temet_work:reviewer".to_owned()));
    }
    let state = route_on(&f, snapshot).await?;

    set_kind(&f, "stage", "stage_cwd").await?;
    set_launcher(&f, "temet_work", "reviewer").await?;
    assert_eq!(given(&state, &f).await?, vec![f.lessons[0]]);
    set_launcher(&f, "temet_work", "builder").await?;
    assert_eq!(given(&state, &f).await?, Vec::<i64>::new());
    set_launcher(&f, "temet_herdr", "reviewer").await?;
    assert_eq!(given(&state, &f).await?, Vec::<i64>::new());

    set_kind(&f, "interactive", "entrypoint_cli").await?;
    set_launcher(&f, "person", "reviewer").await?;
    assert_eq!(given(&state, &f).await?, Vec::<i64>::new());
    Ok(())
}
