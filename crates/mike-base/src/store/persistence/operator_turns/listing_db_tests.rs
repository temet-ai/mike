use sqlx::PgPool;

use crate::store::persistence::operator_turns::ListTurnsFilter;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::test_support::seed_session_turns;

async fn corrected_turns(pool: &PgPool, project: i64) -> anyhow::Result<(i64, Vec<i64>)> {
    let uuid = uuid::Uuid::new_v4();
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(pool)
    .await?;
    seed_session_turns(pool, &uuid.to_string(), project, 4).await?;
    let turns = sqlx::query_scalar(
        "UPDATE memory.operator_turns t
            SET outcome_id = (SELECT id FROM memory.turn_outcomes WHERE code = 'corrected')
          WHERE t.session_id = $1
         RETURNING t.id",
    )
    .bind(session)
    .fetch_all(pool)
    .await?;
    Ok((session, turns))
}

#[tokio::test]
async fn list_turns_corrections_leave_out_turns_no_person_opened() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let pool = fx.handle.pool();
    let (session, mut turns) = corrected_turns(pool, fx.sentinel).await?;
    turns.sort_unstable();
    let openers = [Some("operator"), Some("launcher"), Some("machine"), None];
    for (turn, opened_by) in turns.iter().zip(openers) {
        sqlx::query("UPDATE memory.operator_turns SET opened_by = $2 WHERE id = $1")
            .bind(turn)
            .bind(opened_by)
            .execute(pool)
            .await?;
    }
    let filter = ListTurnsFilter {
        session_db_id: Some(session),
        correction: true,
        limit: 50,
        ..ListTurnsFilter::default()
    };
    let mut listed: Vec<i64> = fx
        .handle
        .list_turns(&filter)
        .await?
        .iter()
        .map(|row| row.turn_id)
        .collect();
    listed.sort_unstable();
    assert_eq!(listed, vec![turns[0], turns[3]]);
    let by_outcome = ListTurnsFilter {
        correction: false,
        outcome: Some("corrected".to_owned()),
        ..filter
    };
    assert_eq!(fx.handle.list_turns(&by_outcome).await?.len(), 4);
    fx.db.cleanup().await
}
