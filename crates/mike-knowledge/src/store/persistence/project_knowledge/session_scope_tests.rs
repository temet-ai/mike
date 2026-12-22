use uuid::Uuid;

use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};
use crate::store::persistence::{PersistError, PersistHandle};

const SENTINEL: &str = "(no project)";
const PROJECT: &str = "session-scope-project";

async fn assign(handle: &PersistHandle, session: Uuid, project: &str) -> anyhow::Result<()> {
    handle
        .assign_session_project(session, project)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(())
}

#[tokio::test]
async fn resolve_lesson_project_session_without_a_project_is_refused() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let project = seed_project(handle.pool(), PROJECT).await?;
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, project_resolution, first_seen, last_seen)
         VALUES ($1, projects.sentinel_id(), 'unresolved', now(), now())",
    )
    .bind(session)
    .execute(handle.pool())
    .await?;
    let resolve = |path: &'static str| {
        let session = session.to_string();
        let knowledge = handle.knowledge();
        async move { knowledge.resolve_lesson_project(&session, path).await }
    };

    let unresolved = resolve(SENTINEL).await;
    assert!(
        matches!(&unresolved, Err(e) if !matches!(e, PersistError::Database(_))),
        "{unresolved:?}"
    );
    assert_eq!(resolve(PROJECT).await?, project);

    assign(&handle, session, SENTINEL).await?;
    let chosen = resolve(PROJECT).await;
    assert!(
        matches!(&chosen, Err(e) if !matches!(e, PersistError::Database(_))),
        "{chosen:?}"
    );
    assign(&handle, session, PROJECT).await?;
    assert_eq!(resolve(SENTINEL).await?, project);
    db.cleanup().await
}
