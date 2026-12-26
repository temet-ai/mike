use chrono::{DateTime, Utc};
use mike::store::persistence::PersistHandle;
use mike::store::persistence::web_repo::WebPersist as _;

use crate::turn_facts::{Fixture, NewTurn, Req, dev_split, fixture, insert_request, insert_turn};

async fn closed_turn(f: &Fixture, request_id: i64, at_secs: i64) -> anyhow::Result<i64> {
    insert_request(f, &Req::primary(request_id, at_secs, "fix the parser")).await?;
    let mut turn = NewTurn::closed(request_id, request_id, at_secs, at_secs + 10);
    turn.final_text = Some("Fixed it and ran the tests.");
    insert_turn(f, &turn).await
}

async fn operator_label(
    f: &Fixture,
    turn: i64,
    outcome: &str,
    reaction: &str,
    delivery: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.operator_turns
            SET outcome_id = (SELECT id FROM memory.turn_outcomes WHERE code = $2),
                outcome_source = 'review'
          WHERE id = $1",
    )
    .bind(turn)
    .bind(outcome)
    .execute(f.handle.pool())
    .await?;
    dev_split(f, turn).await?;
    for (axis, label) in [("reaction", reaction), ("delivery", delivery)] {
        sqlx::query(
            "INSERT INTO eval.labels
                 (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis,
                  label, tier, method, split, source)
             SELECT 'turn', $1, $1, s.id, s.session_uuid, $2, $3, 'gold', 'operator_click', 'dev', 'test'
               FROM sessions.sessions s WHERE s.id = $4",
        )
        .bind(turn)
        .bind(axis)
        .bind(label)
        .bind(f.session_id)
        .execute(f.handle.pool())
        .await?;
    }
    Ok(())
}

async fn ledger(f: &Fixture, request_id: i64, kind: &str, source: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.ask_ledger_entries
             (session_id, kind, content, request_id, kind_source, keyword_kind)
         VALUES ($1, $2, 'that is still broken', $3, $4, 'clarification')",
    )
    .bind(f.session_id)
    .bind(kind)
    .bind(request_id)
    .bind(source)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

type Counts = (i64, i64, i64, i64, i64, i64);

async fn row_counts(f: &Fixture) -> anyhow::Result<Counts> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM decisions.records),
                (SELECT count(*) FROM decisions.outcomes),
                (SELECT count(*) FROM llm.calls),
                (SELECT count(*) FROM memory.operator_turns),
                (SELECT count(*) FROM memory.ask_ledger_entries),
                (SELECT count(*) FROM eval.labels)",
    )
    .fetch_one(f.handle.pool())
    .await?)
}

async fn seed(f: &Fixture) -> anyhow::Result<i64> {
    let labelled = closed_turn(f, 9700, 0).await?;
    operator_label(f, labelled, "corrected", "corrected", "delivered").await?;
    closed_turn(f, 9710, 100).await?;

    ledger(f, 9800, "correction", "review").await?;
    ledger(f, 9801, "correction", "keyword").await?;
    ledger(f, 9802, "initial", "review").await?;
    Ok(labelled)
}

#[tokio::test]
async fn replay_readers_return_the_labelled_items_and_write_nothing() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let labelled = seed(&f).await?;
    let before = row_counts(&f).await?;
    let reader = PersistHandle::connect_read_only(&f.db.database_url).await?;
    let since = DateTime::<Utc>::UNIX_EPOCH;

    let turns = reader.web().replay_turn_judge_items(since, 100).await?;
    assert_eq!(turns.len(), 1, "only the operator-labelled turn: {turns:?}");
    assert_eq!(turns[0].turn_id, labelled);
    assert_eq!(turns[0].outcome, "corrected");
    assert_eq!(turns[0].gold_reaction.as_deref(), Some("corrected"));
    assert_eq!(turns[0].gold_delivery.as_deref(), Some("delivered"));
    assert_eq!(turns[0].live_reaction, None);

    let corrections = reader.web().replay_correction_items(since, 100).await?;
    assert_eq!(
        corrections.len(),
        1,
        "only the operator-set correction: {corrections:?}"
    );
    assert_eq!(corrections[0].request_id, 9800);
    assert_eq!(corrections[0].kind, "correction");
    assert_eq!(
        corrections[0].keyword_kind.as_deref(),
        Some("clarification")
    );

    assert_eq!(
        row_counts(&f).await?,
        before,
        "a replay read must not write"
    );
    let write = sqlx::query("DELETE FROM memory.ask_ledger_entries")
        .execute(reader.pool())
        .await;
    assert!(write.is_err(), "the replay connection must refuse writes");
    assert_eq!(row_counts(&f).await?, before);
    Ok(())
}

#[tokio::test]
async fn replay_readers_leave_out_a_session_once_any_of_its_turns_is_left_out() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let labelled = seed(&f).await?;
    let since = DateTime::<Utc>::UNIX_EPOCH;
    let read = async || {
        let web = f.handle.web();
        let turns = web.replay_turn_judge_items(since, 100).await?;
        let corrections = web.replay_correction_items(since, 100).await?;
        anyhow::Ok((turns.len(), corrections.len()))
    };
    assert_eq!(read().await?, (1, 1));
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('replay', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, t.id, 'probe_prompt', batch.id
           FROM batch, memory.operator_turns t
          WHERE t.session_id = $1 AND t.id <> $2",
    )
    .bind(f.session_id)
    .bind(labelled)
    .execute(f.handle.pool())
    .await?;
    assert_eq!(
        read().await?,
        (0, 0),
        "another turn of the session is left out"
    );
    Ok(())
}
