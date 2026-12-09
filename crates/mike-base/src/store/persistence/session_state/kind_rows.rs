use sqlx::PgPool;

use super::test_rows::uuid_of;
use crate::store::persistence::operator_turns::eligibility::eligible_without_verdict;
use crate::store::persistence::test_support::seed_session_turns;

pub(super) async fn class_row(
    pool: &PgPool,
    session_id: i64,
    project: i64,
    class: &str,
    rule: &str,
) -> anyhow::Result<()> {
    let uuid = uuid_of(pool, session_id).await?;
    seed_session_turns(pool, &uuid.to_string(), project, 1).await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
             ended_on_version, session_class, session_class_rule)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled', 0, 0, false, false,
                'next_prompt', 'none', 'test', $2, $3
           FROM memory.operator_turns t
          WHERE t.session_id = $1
          ORDER BY t.id DESC
          LIMIT 1",
    )
    .bind(session_id)
    .bind(class)
    .bind(rule)
    .execute(pool)
    .await?;
    Ok(())
}

pub(super) async fn set_kind(
    pool: &PgPool,
    session_id: i64,
    kind: &str,
    rule: &str,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE sessions.sessions SET kind = $2, kind_rule = $3 WHERE id = $1")
        .bind(session_id)
        .bind(kind)
        .bind(rule)
        .execute(pool)
        .await?;
    Ok(())
}

pub(super) async fn kind_of(
    pool: &PgPool,
    session_id: i64,
) -> anyhow::Result<(Option<String>, Option<String>)> {
    Ok(
        sqlx::query_as("SELECT kind, kind_rule FROM sessions.sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(pool)
            .await?,
    )
}

pub(super) fn kind(kind: &str, rule: &str) -> (Option<String>, Option<String>) {
    (Some(kind.to_owned()), Some(rule.to_owned()))
}

pub(super) async fn judge_eligible(pool: &PgPool, session_id: i64) -> anyhow::Result<bool> {
    let sql = format!(
        "SELECT count(*) {} AND t.session_id = $2",
        eligible_without_verdict()
    );
    let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(0_i64)
        .bind(session_id)
        .fetch_one(pool)
        .await?;
    Ok(count > 0)
}
