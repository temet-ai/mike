use crate::store::persistence::PersistError;

pub async fn materialize_turn_aggregates(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    turn_id: i64,
) -> Result<(), PersistError> {
    sqlx::query_file!(
        "src/store/persistence/operator_turns/materialize.sql",
        turn_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
