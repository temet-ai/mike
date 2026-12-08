use std::time::Duration;

use uuid::Uuid;

use super::db_tests::{Env, apply_stage};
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
    let mut toggles = (**env.state.feature_toggle_overlay.load()).clone();
    toggles.workspace_briefing = true;
    env.state
        .feature_toggle_overlay
        .store(std::sync::Arc::new(toggles));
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
