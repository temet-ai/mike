use std::time::Duration;

use uuid::Uuid;

use super::db_tests::{Env, apply_stage};
use super::{WorkspaceBriefingOutcome, render_workspace_briefing};
use crate::proxy::engine::workspace_register::await_workspace_registration;
use crate::store::persistence::workspace::{RegisterWorkspaceSession, RegisteredWorkspaceSession};

fn registration<'a>(session_uuid: Uuid, cwd: &'a str) -> RegisterWorkspaceSession<'a> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: None,
        cwd,
        worktree: None,
        registered_via: "hook",
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

fn header(path: &str) -> String {
    format!("({path}).")
}

fn enable_briefing(env: &Env) {
    let mut toggles = (*env.state.in_force.toggles()).clone();
    toggles.workspace_briefing = true;
    env.state.in_force.set_toggles(toggles);
}

async fn register(
    env: &Env,
    session: Uuid,
    cwd: &str,
) -> anyhow::Result<RegisteredWorkspaceSession> {
    Ok(env
        .persist
        .register_workspace_session(registration(session, cwd))
        .await?)
}

#[tokio::test]
async fn briefing_own_path_is_session_location_root() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    enable_briefing(&env);
    let root = env.located_root("briefing-parent").await?;
    let parent = Uuid::new_v4();
    let placed = register(&env, parent, &format!("{root}/crates")).await?;
    assert_eq!(placed.root_path.as_deref(), Some(root.as_str()));
    let child = Uuid::new_v4();
    let scratch = format!("/tmp/claude-1000/briefing/{parent}/scratchpad");
    assert!(env.state.session_places.place(&child.to_string()).is_none());
    let body = apply_stage(&env.state, &child.to_string(), &scratch).await?;
    let text = String::from_utf8_lossy(body.body()).to_string();
    assert!(text.contains(&header(&root)), "{text}");
    env.cleanup().await
}

#[tokio::test]
async fn context_route_briefing_reads_registered_location_root() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    enable_briefing(&env);
    let root = env.located_root("briefing-context").await?;
    let cwd = format!("{root}/deeper/still");
    let session = Uuid::new_v4();
    let blocks = crate::reminders::client_context::prompt_context_within(
        &env.state,
        session,
        &session.to_string(),
        &cwd,
        Duration::from_secs(30),
    )
    .await;
    let text = blocks
        .iter()
        .map(|block| block.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains(&header(&root)), "{text}");
    assert!(!text.contains(&header(&cwd)), "{text}");
    env.cleanup().await
}

#[tokio::test]
async fn briefing_own_path_on_second_registration_is_location_root() -> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let root = env.located_root("briefing-second").await?;
    let session = Uuid::new_v4();
    let cwd = format!("{root}/src");
    let first = register(&env, session, &cwd).await?;
    let second = register(&env, session, &cwd).await?;
    assert_eq!(first.location_uuid, second.location_uuid);
    assert_eq!(second.root_path.as_deref(), Some(root.as_str()));
    assert_eq!(
        super::own_path(&env.persist, &second).await.as_deref(),
        Some(root.as_str())
    );
    env.cleanup().await
}

#[tokio::test]
async fn briefing_own_path_for_operator_assigned_session_is_project_root_on_its_machine()
-> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let root = env.located_root("briefing-operator").await?;
    let session = Uuid::new_v4();
    let elsewhere = format!("/srv/briefing-elsewhere-{}", Uuid::new_v4());
    register(&env, session, &elsewhere).await?;
    env.persist
        .assign_session_project(session, &root)
        .await
        .map_err(|error| anyhow::anyhow!("operator assignment failed: {error:?}"))?;
    let registered = register(&env, session, &elsewhere).await?;
    assert_eq!(registered.location_uuid, None);
    assert_eq!(registered.project_resolution, "operator");
    assert_eq!(
        super::own_path(&env.persist, &registered).await.as_deref(),
        Some(root.as_str())
    );
    env.cleanup().await
}

const NO_PROJECT: &str = "workspace_briefing_no_project";
const BETWEEN_REQUESTS: Duration = Duration::from_millis(50);
const PATIENCE: Duration = Duration::from_secs(5);

async fn registered_then_forgotten(env: &Env, root: &str) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    let id = session.to_string();
    anyhow::ensure!(
        await_workspace_registration(&env.state, &id, root)
            .await
            .is_some(),
        "{id} must register"
    );
    env.state.session_places.forget(&id);
    anyhow::ensure!(env.state.session_places.place(&id).is_none(), "{id}");
    Ok(session)
}

async fn briefing_text(env: &Env, session: Uuid, root: &str) -> Result<String, &'static str> {
    render_workspace_briefing(&env.state, &session.to_string(), root)
        .await
        .map(|(briefing, _)| briefing.text())
        .map_err(|outcome: WorkspaceBriefingOutcome| {
            outcome.early_reason_code().unwrap_or("delivered")
        })
}

#[tokio::test]
async fn briefing_of_a_session_whose_place_left_memory_after_it_registered_is_rendered()
-> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let root = env.located_root("briefing-forgotten").await?;
    let session = registered_then_forgotten(&env, &root).await?;

    let text = tokio::time::timeout(PATIENCE, async {
        loop {
            match briefing_text(&env, session, &root).await {
                Err(NO_PROJECT) => {
                    tokio::time::sleep(BETWEEN_REQUESTS).await;
                    env.state.session_places.forget(&session.to_string());
                }
                rendered => return rendered,
            }
        }
    })
    .await?
    .map_err(|reason| anyhow::anyhow!("no briefing: {reason}"))?;

    assert!(text.contains(&header(&root)), "{text}");
    env.cleanup().await
}

#[tokio::test]
async fn briefing_of_a_session_stored_in_another_project_than_it_registered_in_is_withheld()
-> anyhow::Result<()> {
    let Some(env) = Env::boot().await? else {
        return Ok(());
    };
    let root = env.located_root("briefing-registered").await?;
    let stored = env.located_root("briefing-stored").await?;
    let session = registered_then_forgotten(&env, &root).await?;
    env.persist
        .assign_session_project(session, &stored)
        .await
        .map_err(|error| anyhow::anyhow!("operator assignment failed: {error:?}"))?;
    let id = session.to_string();
    env.state.session_places.forget(&id);

    let read = tokio::time::timeout(PATIENCE, async {
        loop {
            assert_eq!(briefing_text(&env, session, &root).await, Err(NO_PROJECT));
            if let Some(place) = env.state.session_places.place(&id) {
                return place;
            }
            tokio::time::sleep(BETWEEN_REQUESTS).await;
        }
    })
    .await?;
    let from_memory = briefing_text(&env, session, &root).await;

    let registered = await_workspace_registration(&env.state, &id, &root).await;
    assert!(registered.is_some_and(|seen| seen.project_id != read.project_id));
    assert_eq!(from_memory, Err(NO_PROJECT));
    env.cleanup().await
}
