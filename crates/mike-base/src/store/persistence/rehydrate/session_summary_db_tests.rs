use uuid::Uuid;

use super::super::session_filtered::{SessionListFilterParams, list_sessions_paginated_filtered};
use crate::store::persistence::rehydrate::PageWindow;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::types::SortOrder;

async fn named_project_with_session(
    handle: &PersistHandle,
    name: &str,
) -> anyhow::Result<(i64, String)> {
    let project = seed_project(handle.pool(), &format!("/srv/x/{name}")).await?;
    sqlx::query("UPDATE projects.projects SET display_name = $2 WHERE id = $1")
        .bind(project)
        .bind(name)
        .execute(handle.pool())
        .await?;
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, NOW(), NOW())",
    )
    .bind(session)
    .bind(project)
    .execute(handle.pool())
    .await?;
    Ok((project, session.to_string()))
}

async fn listed(handle: &PersistHandle, project: &str) -> Result<Vec<String>, PersistError> {
    let project_id = handle.project_filter(Some(project)).await?;
    let rows = list_sessions_paginated_filtered(
        handle.pool(),
        SessionListFilterParams {
            window: PageWindow {
                offset: 0,
                limit: 50,
                order: SortOrder::Desc,
                date_from: None,
                date_to: None,
                cursor: None,
            },
            search: None,
            min_request_count: None,
            project_id,
            machine: None,
            launchers: &[],
            issue: None,
        },
    )
    .await?;
    Ok(rows.into_iter().map(|row| row.session_id).collect())
}

#[tokio::test]
async fn list_filter_project_is_selector_not_substring() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let (mike, mike_session) = named_project_with_session(&handle, "mike").await?;
    named_project_with_session(&handle, "mike-artifacts").await?;

    assert_eq!(listed(&handle, "mike").await?, vec![mike_session.clone()]);

    match listed(&handle, "mik").await {
        Err(PersistError::UnknownProject(message)) => {
            assert!(message.contains("near"), "{message}");
            assert!(message.contains("mike-artifacts"), "{message}");
            assert!(
                message.replace("mike-artifacts", "").contains("mike"),
                "{message}"
            );
        }
        other => anyhow::bail!("expected UnknownProject, got {other:?}"),
    }

    let uuid: Uuid = sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
        .bind(mike)
        .fetch_one(handle.pool())
        .await?;
    assert_eq!(
        listed(&handle, &uuid.to_string()).await?,
        vec![mike_session]
    );

    handle.pool().close().await;
    db.cleanup().await?;
    Ok(())
}
