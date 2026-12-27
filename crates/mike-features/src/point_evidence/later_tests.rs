use chrono::{Duration, Utc};

use super::super::later_fixture::seed;
use super::{meanings, pauses, phrases, replies};
use crate::llm::decisions::learning::Synced;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

type Label = (String, String, String, String);

async fn that_count(persist: &PersistHandle) -> anyhow::Result<Vec<Label>> {
    Ok(sqlx::query_as(
        "SELECT source, item_key, target, coalesce(incumbent, '-') FROM decisions.learning_evidence
          WHERE decisions.learning_example_stands(id) AND NOT whole_point
          ORDER BY source, item_key",
    )
    .fetch_all(persist.pool())
    .await?)
}

async fn collected(persist: &PersistHandle) -> anyhow::Result<Synced> {
    let since = Utc::now() - Duration::days(1);
    let mut synced = pauses(persist, since).await?;
    synced = synced.and(meanings(persist, since).await?);
    synced = synced.and(replies(persist, since).await?);
    Ok(synced.and(phrases(persist, since).await?))
}

async fn done(persist: &PersistHandle, change: &'static str) -> anyhow::Result<u64> {
    Ok(sqlx::query(change)
        .execute(persist.pool())
        .await?
        .rows_affected())
}

fn label(source: &str, item: &str, target: &str, incumbent: &str) -> Label {
    [source, item, target, incumbent].map(str::to_owned).into()
}

#[tokio::test]
async fn later_events_label_a_case_once_and_take_the_label_back_when_they_fall()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    seed(&persist).await?;

    let first = collected(&persist).await?;
    let all = vec![
        label("operator_meant_v1", "turn:31", "false", "true"),
        label("operator_on_return_v1", "session:2/turns:1", "failure", "-"),
        label("operator_on_return_v1", "session:6/turns:1", "success", "-"),
        label(
            "operator_set_scope_v1",
            "request:5100/avoiding_work/57",
            "false",
            "-",
        ),
        label("operator_set_scope_v1", "request:5200", "false", "-"),
        label("reply_carried_out_v1", "turn:41", "accepted", "-"),
        label(
            "session_went_on_alone_v1",
            "session:8/turns:1",
            "in_progress",
            "-",
        ),
    ];
    assert_eq!(that_count(&persist).await?, all);
    assert_eq!((first.added, first.refused), (7, 0));

    let again = collected(&persist).await?;
    assert_eq!((again.written(), again.unchanged), (0, 7));

    let corrected =
        "UPDATE memory.operator_turns SET user_prompt = 'you missed the docs' WHERE id = 22";
    assert_eq!(done(&persist, corrected).await?, 1);
    assert_eq!(collected(&persist).await?.revised, 1);
    let outcomes = that_count(&persist).await?;
    assert_eq!(
        outcomes[1],
        label("operator_on_return_v1", "session:2/turns:1", "partial", "-")
    );

    let unsaid = "UPDATE memory.operator_turns SET user_prompt = 'now the docs' WHERE id = 22";
    assert_eq!(done(&persist, unsaid).await?, 1);
    let failed = "UPDATE tools.results SET is_error = true WHERE tool_use_id = 4200";
    assert_eq!(done(&persist, failed).await?, 1);
    assert_eq!(collected(&persist).await?.withdrawn, 2);

    let left_out = "INSERT INTO eval.population_exclusions
                        (session_id, operator_turn_id, reason, import_batch_id)
                    SELECT session_id, id, 'probe_prompt', 1 FROM memory.operator_turns
                     WHERE id IN (81, 33, 51, 61)";
    assert_eq!(done(&persist, left_out).await?, 4);
    assert!(that_count(&persist).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}
