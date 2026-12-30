use chrono::{Duration, Utc};

use super::{
    CALLED_AN_EXCUSE, RESTATED, found_directives, found_excuses, probes, sessions, stored,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn that_stand(persist: &PersistHandle) -> anyhow::Result<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT source FROM decisions.learning_examples
          WHERE decisions.learning_example_stands(id) ORDER BY source",
    )
    .fetch_all(persist.pool())
    .await?)
}

async fn done(persist: &PersistHandle, change: &'static str) -> anyhow::Result<u64> {
    Ok(sqlx::query(change)
        .execute(persist.pool())
        .await?
        .rows_affected())
}

#[tokio::test]
async fn an_example_falls_once_a_turn_it_was_made_from_changes_or_is_left_out() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let mut tx = persist.pool().begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(include_str!(
        "../../tests/fixtures/point_evidence_origins.sql"
    ))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let since = Utc::now() - Duration::days(1);
    assert_eq!(probes(&persist, since).await?.added, 1);
    for (source, found) in [
        (CALLED_AN_EXCUSE, found_excuses(&persist, since).await?),
        (RESTATED, found_directives(&persist, since).await?),
    ] {
        assert_eq!(stored(&persist, source, &found, since).await?.added, 1);
    }
    assert_eq!(sessions(&persist, since).await?.added, 1);
    let all = [
        "operator_called_excuse",
        "operator_restated",
        "own_issue_landed",
        "session_commit",
    ];
    assert_eq!(that_stand(&persist).await?, all);

    let edited = "UPDATE memory.operator_turns SET user_prompt = user_prompt || ' (edited)'
                   WHERE id IN (11, 22, 32)";
    assert_eq!(done(&persist, edited).await?, 3);
    assert_eq!(that_stand(&persist).await?, ["own_issue_landed"]);
    let undone =
        "UPDATE memory.operator_turns SET user_prompt = replace(user_prompt, ' (edited)', '')
                   WHERE id IN (11, 22, 32)";
    assert_eq!(done(&persist, undone).await?, 3);
    assert_eq!(that_stand(&persist).await?, all);

    let left_out = "INSERT INTO eval.population_exclusions
                        (session_id, operator_turn_id, reason, import_batch_id)
                    SELECT session_id, id, 'probe_prompt', 1 FROM memory.operator_turns
                     WHERE id IN (11, 21, 31, 42)";
    assert_eq!(done(&persist, left_out).await?, 4);
    assert!(that_stand(&persist).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}
