use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::workspace::RegisterWorkspaceSession;

fn registration<'a>(
    session_uuid: uuid::Uuid,
    cwd: &'a str,
    via: &'a str,
) -> RegisterWorkspaceSession<'a> {
    RegisterWorkspaceSession {
        session_uuid,
        project_path: Some(cwd),
        cwd,
        worktree: None,
        registered_via: via,
        intent: None,
        role: None,
        name: None,
        instructions: None,
        pid: None,
    }
}

async fn recorded(
    handle: &PersistHandle,
    session_uuid: uuid::Uuid,
) -> anyhow::Result<(String, String, String)> {
    Ok(sqlx::query_as(
        "SELECT s.cwd, r.cwd, r.registered_via
           FROM sessions.sessions s
           JOIN workspace.session_registrations r ON r.session_id = s.id
          WHERE s.session_uuid = $1",
    )
    .bind(session_uuid)
    .fetch_one(&handle.pool)
    .await?)
}

#[tokio::test]
async fn passive_registration_after_the_launcher_keeps_the_launchers_folder() -> anyhow::Result<()>
{
    let fx = Fixture::shared().await?;
    let handle = &fx.handle;
    let session = uuid::Uuid::new_v4();
    let key = session.to_string();
    let exact = fx.root("forge/buildgate");
    let guessed = fx.root("forge");
    let project = fx.project("forge/buildgate").await?;
    let other = fx.project("forge").await?;
    let location = fx.location(project, &exact).await?;
    let next = fx.location(other, &guessed).await?;
    handle
        .register_workspace_session(registration(session, &exact, "launcher"))
        .await?;
    let map = handle.session_place_map();
    let ticket = handle.admission_ticket(session);
    assert_eq!(map.get(&key), Some(project));
    handle
        .register_workspace_session(registration(session, &exact, "launcher"))
        .await?;
    assert_eq!(handle.admission_ticket(session), ticket);
    assert_eq!(map.get(&key), Some(project));

    map.forget(&key);
    let pending = handle.admission_ticket(session);
    let observed = handle
        .register_workspace_session(registration(session, &guessed, "passive"))
        .await?;
    assert_eq!(handle.admission_ticket(session), pending);
    assert_eq!(observed.registered_via, "launcher");
    assert_eq!(observed.project_id, project);
    assert_eq!(observed.location_uuid, Some(location));
    assert_eq!(fx.placed(session).await?.location, Some(location));
    assert_eq!(
        recorded(handle, session).await?,
        (exact.clone(), exact, "launcher".to_owned())
    );
    handle
        .register_workspace_session(registration(session, &guessed, "launcher"))
        .await?;
    assert_ne!(handle.admission_ticket(session), pending);
    assert_eq!(map.get(&key), Some(other));
    assert_eq!(fx.placed(session).await?.location, Some(next));
    fx.db.cleanup().await
}

#[tokio::test]
async fn the_launcher_replaces_an_earlier_passive_guess() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let handle = &fx.handle;
    let session = uuid::Uuid::new_v4();
    let exact = fx.root("forge/hyprlint");
    let guessed = fx.root("forge");
    let first = fx.project("forge").await?;
    let second = fx.project("forge/hyprlint").await?;
    let previous = fx.location(first, &guessed).await?;
    let next = fx.location(second, &exact).await?;
    handle
        .register_workspace_session(registration(session, &guessed, "passive"))
        .await?;
    assert_eq!(fx.placed(session).await?.location, Some(previous));
    handle
        .register_workspace_session(registration(session, &exact, "launcher"))
        .await?;
    assert_eq!(fx.placed(session).await?.location, Some(next));
    assert_eq!(
        handle.session_place_map().get(&session.to_string()),
        Some(second)
    );
    assert_eq!(
        recorded(handle, session).await?,
        (exact.clone(), exact, "launcher".to_owned())
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn delayed_passive_placement_cannot_move_a_newer_managed_registration() -> anyhow::Result<()>
{
    use super::super::flow_admission::resolve_registration_session;
    use super::super::registration_place::RegistrationRow;
    use crate::store::persistence::session_tree::SightedVia;
    use crate::workspace::RegisteredVia;

    let fx = Fixture::shared().await?;
    let managed = fx.second_handle(fx.machine).await?;
    let session = uuid::Uuid::new_v4();
    let a = fx.project("managed").await?;
    let b = fx.project("passive").await?;
    let root = fx.root("managed");
    let observed = fx.root("passive");
    let location = fx.location(a, &root).await?;
    fx.location(b, &observed).await?;

    let sighting = fx
        .handle
        .sighting(session, SightedVia::Registration(RegisteredVia::Passive))?
        .with_cwd(Some(&observed));
    let mut tx = fx.handle.pool().begin().await?;
    let (admission, flow_admission) = resolve_registration_session(&mut tx, &sighting).await?;
    let lease_expires_at = chrono::Utc::now() + chrono::Duration::minutes(5);
    let (project, owner) = super::upsert_registration_row(
        &mut tx,
        admission.session_id,
        b,
        &registration(session, &observed, "passive"),
        "passive",
        lease_expires_at,
    )
    .await?;
    tx.commit().await?;
    assert_eq!((project, owner), (b, RegisteredVia::Passive));

    let hook = managed
        .register_workspace_session(registration(session, &root, "hook"))
        .await?;
    assert_eq!(hook.location_uuid, Some(location));
    let before = fx.placed(session).await?;
    let late = fx
        .handle
        .registered_session(
            admission,
            project,
            &sighting,
            RegistrationRow {
                flow_admission,
                registered_via: owner.as_db_str(),
                lease_expires_at,
            },
        )
        .await?;
    assert_eq!(fx.placed(session).await?, before);
    assert_eq!((late.project_id, late.location_uuid), (a, Some(location)));
    assert_eq!(
        recorded(&managed, session).await?,
        (root.clone(), root, "hook".into())
    );
    assert_eq!(
        fx.handle.session_place_map().get(&session.to_string()),
        Some(a)
    );
    fx.db.cleanup().await
}
