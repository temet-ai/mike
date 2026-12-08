use reqwest::StatusCode;
use serde_json::json;
use uuid::Uuid;

use super::api_handlers_project_identity_tests::Inspect;
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::project_identity::ProjectIdentity;
use crate::store::persistence::{PersistHandle, test_support::acquire_ephemeral_db};

async fn inspect_on(handle: &PersistHandle) -> anyhow::Result<Inspect> {
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());
    Inspect::start(state).await
}

async fn located_project(
    handle: &PersistHandle,
    machine: Uuid,
    root: &str,
) -> anyhow::Result<(ProjectIdentity, Uuid)> {
    let project = handle
        .define_knowledge_project("Located project", Uuid::new_v4())
        .await?;
    let location = handle
        .add_location(project.id, machine, root)
        .await?
        .location()
        .ok_or_else(|| anyhow::anyhow!("{root} was not added as a location"))?;
    Ok((project, location))
}

#[tokio::test]
async fn projects_locate_returns_uuid_for_path_on_machine() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_named_machine(handle.pool(), machine, "Studio")
        .await?;
    let root = "/srv/locate/app";
    let (project, location) = located_project(&handle, machine, root).await?;
    let inspect = inspect_on(&handle).await?;
    let path = format!("{root}/sub");
    let machine_uuid = machine.to_string();
    for selector in [machine_uuid.as_str(), "Studio"] {
        let (status, body) = inspect
            .get_query(
                "/api/projects/locate",
                &[("path", &path), ("machine", selector)],
            )
            .await?;
        assert_eq!(status, StatusCode::OK, "{selector}: {body}");
        assert_eq!(body["project_uuid"], project.project_uuid.to_string());
        assert_eq!(body["location_uuid"], location.to_string());
        assert_eq!(body["root"], root);
    }
    inspect.stop();
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn projects_locate_unknown_is_404() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_named_machine(handle.pool(), machine, "Studio")
        .await?;
    located_project(&handle, machine, "/srv/locate/app").await?;
    let inspect = inspect_on(&handle).await?;
    let machine_uuid = machine.to_string();
    let (status, body) = inspect
        .get_query(
            "/api/projects/locate",
            &[("path", "/srv/elsewhere/app"), ("machine", &machine_uuid)],
        )
        .await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["path"], "/srv/elsewhere/app");
    inspect.stop();
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn project_route_accepts_legacy_token_path_and_uuid() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let host = Uuid::new_v4();
    crate::store::persistence::test_support::seed_named_machine(handle.pool(), host, "Host")
        .await?;
    handle.set_host_machine(host);
    let root = "/srv/route/app";
    let (project, _) = located_project(&handle, host, root).await?;
    let inspect = inspect_on(&handle).await?;
    let uuid = project.project_uuid.to_string();
    let token = format!("mike:{uuid}");
    for segments in [
        vec!["api", "projects", "by-path", token.as_str()],
        vec!["api", "projects", "by-path", root],
        vec!["api", "projects", uuid.as_str()],
    ] {
        let (status, body) = inspect.get(&segments).await?;
        assert_eq!(status, StatusCode::OK, "{segments:?}: {body}");
        assert_eq!(body["project_uuid"], uuid, "{segments:?}");
    }
    for (selector, name) in [
        (token.as_str(), "By token"),
        (root, "By path"),
        (uuid.as_str(), "By uuid"),
    ] {
        let (status, body) = inspect
            .patch(
                &["api", "projects", selector, "name"],
                json!({"custom_name": name}),
            )
            .await?;
        assert_eq!(status, StatusCode::OK, "{selector}: {body}");
        assert_eq!(body["project_uuid"], uuid, "{selector}");
        let (_, detail) = inspect.get(&["api", "projects", uuid.as_str()]).await?;
        assert_eq!(detail["custom_name"], name, "{selector}");
    }
    inspect.stop();
    db.cleanup().await?;
    Ok(())
}
