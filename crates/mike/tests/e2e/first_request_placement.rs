use std::sync::Arc;

use mike::state::AppState;
use mike::store::persistence::workspace::RegisterWorkspaceSession;
use tokio::sync::OnceCell;
use uuid::Uuid;

pub(crate) async fn registered(
    state: &AppState,
    cwd: &str,
    project: i64,
) -> anyhow::Result<String> {
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("missing persistence"))?;
    let session_uuid = Uuid::new_v4();
    let registration = persist
        .register_workspace_session(RegisterWorkspaceSession {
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
        })
        .await?;
    assert_eq!(registration.project_id, project);
    assert!(registration.location_uuid.is_some());
    let session = session_uuid.to_string();
    state.session_places.forget(&session);
    assert_eq!(state.session_places.get(&session), None);
    Ok(session)
}

pub(crate) fn registration_pending(state: &AppState) -> String {
    let session = Uuid::new_v4().to_string();
    state
        .workspace_registration_cells
        .insert(session.clone(), Arc::new(OnceCell::new()));
    assert_eq!(state.session_places.get(&session), None);
    session
}
