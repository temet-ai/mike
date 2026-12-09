use super::*;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn chunk(chunk_role: &'static str) -> PendingChunk {
    PendingChunk {
        chunk_idx: 0,
        chunk_role,
        chunk_text: String::new(),
    }
}

#[tokio::test]
async fn resolve_chunk_role_ids_after_first_lookup_reads_no_database() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect_existing(&db.database_url).await?;
    let plan = [chunk("prompt"), chunk("assistant"), chunk("prompt")];
    let first = resolve_chunk_role_ids(&handle, &plan).await?;
    assert_eq!(first.len(), 2);

    handle.pool.close().await;
    let second = resolve_chunk_role_ids(&handle, &plan).await?;
    assert_eq!(first, second);
    db.cleanup().await
}

#[tokio::test]
async fn resolve_chunk_role_ids_with_unknown_code_errors() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect_existing(&db.database_url).await?;
    let result = resolve_chunk_role_ids(&handle, &[chunk("no-such-role")]).await;
    let Err(PersistError::DataInvariant(message)) = result else {
        anyhow::bail!("expected a DataInvariant error, got {result:?}");
    };
    assert!(message.contains("no-such-role"));
    db.cleanup().await
}
