use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

async fn five_turns(persist: &PersistHandle) -> anyhow::Result<Vec<i64>> {
    let uuid = Uuid::new_v4();
    let project = seed_project(persist.pool(), &format!("/prelabel/{uuid}")).await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, 5).await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts
             (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
              prompt_kind_at_close, next_state, next_state_at_close, next_genuine_turn_id,
              next_genuine_request_id, text_chars, text_cut_at, aborted, interrupted, close_cause,
              ended_on, ended_on_version)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
                CASE WHEN next.id IS NULL THEN 'pending' ELSE 'resolved' END, 'pending', next.id,
                next.start_request_id, 0, 0, false, false, 'next_prompt', 'report', 'test'
           FROM memory.operator_turns t
           LEFT JOIN LATERAL (
                SELECT n.id, n.start_request_id FROM memory.operator_turns n
                 WHERE n.session_id = t.session_id AND n.id > t.id ORDER BY n.id LIMIT 1) next ON true
          WHERE t.session_id = $1
         ON CONFLICT (operator_turn_id) DO UPDATE
            SET next_state = excluded.next_state,
                next_genuine_turn_id = excluded.next_genuine_turn_id,
                next_genuine_request_id = excluded.next_genuine_request_id",
    )
    .bind(session)
    .execute(persist.pool())
    .await?;
    let turns = sqlx::query_scalar(
        "SELECT id FROM memory.operator_turns WHERE session_id = $1 ORDER BY id",
    );
    Ok(turns.bind(session).fetch_all(persist.pool()).await?)
}

async fn leave_out(persist: &PersistHandle, turn: i64, whole_session: bool) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES (gen_random_uuid()::text, '{}', '{}', 'a test') RETURNING id)
         INSERT INTO eval.population_exclusions
             (session_id, operator_turn_id, reason, import_batch_id)
         SELECT t.session_id, CASE WHEN $2 THEN NULL ELSE t.id END, 'probe_prompt', batch.id
           FROM memory.operator_turns t CROSS JOIN batch
          WHERE t.id = $1",
    )
    .bind(turn)
    .bind(whole_session)
    .execute(persist.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn prelabel_turns_never_gives_a_left_out_text_and_goes_on_to_the_next_turn()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let persist = server.acquire().await?.persist().await?;
    let turns = five_turns(&persist).await?;
    let read = async |most: usize| -> anyhow::Result<Vec<i64>> {
        let found = persist.eval().prelabel_turns(&turns, most).await?;
        Ok(found.into_iter().map(|turn| turn.turn_id).collect())
    };
    assert_eq!(read(10).await?, turns);
    leave_out(&persist, turns[1], false).await?;
    assert_eq!(
        read(10).await?,
        turns[2..],
        "the first turn's reply is in the second"
    );
    assert_eq!(read(1).await?, [turns[2]], "a left-out turn takes no place");
    leave_out(&persist, turns[4], true).await?;
    assert!(read(10).await?.is_empty());
    Ok(())
}
