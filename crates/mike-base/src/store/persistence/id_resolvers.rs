use super::PersistError;

#[cfg(any(test, feature = "test-seams"))]
pub use super::test_support::sessions::resolve_session_id;

pub async fn resolve_tool_use_id<'e, E>(
    executor: E,
    tool_id: &str,
) -> Result<Option<i64>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    let id = sqlx::query_scalar!(
        "SELECT id FROM tools.uses WHERE wire_tool_use_id = $1",
        tool_id
    )
    .fetch_optional(executor)
    .await?;
    Ok(id)
}

pub async fn resolve_or_create_agent_id<'e, E>(executor: E, name: &str) -> Result<i64, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    let id = sqlx::query_scalar!(
        r#"INSERT INTO agents.agents (name)
             VALUES ($1)
             ON CONFLICT (LOWER(name)) DO SELECT
             RETURNING id AS "id!""#,
        name,
    )
    .fetch_one(executor)
    .await?;
    Ok(id)
}

pub async fn resolve_agent_id_by_uuid<'e, E>(
    executor: E,
    uuid: uuid::Uuid,
) -> Result<Option<i64>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    let id = sqlx::query_scalar!("SELECT id FROM agents.agents WHERE uuid = $1", uuid)
        .fetch_optional(executor)
        .await?;
    Ok(id)
}

pub async fn resolve_lesson_id_by_uuid<'e, E>(
    executor: E,
    uuid: uuid::Uuid,
) -> Result<Option<i64>, PersistError>
where
    E: sqlx::PgExecutor<'e>,
{
    let id = sqlx::query_scalar!("SELECT id FROM memory.lessons WHERE uuid = $1", uuid)
        .fetch_optional(executor)
        .await?;
    Ok(id)
}
