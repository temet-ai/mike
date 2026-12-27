use chrono::{DateTime, Utc};

use super::{Fixture, held, open, settle_items, supplied};

pub(super) async fn verify(f: &Fixture, now: DateTime<Utc>) -> anyhow::Result<()> {
    let [first, second, carrier] = [f.requests[0], f.requests[1], f.requests[2]];
    let checked = supplied(f, carrier, "Run `tool check --all`.").await?;
    let started = supplied(f, carrier, "Run `tool start --all`.").await?;
    sqlx::query(
        "WITH same_turn AS (
             UPDATE requests.requests r SET operator_turn_id = earlier.operator_turn_id
               FROM requests.requests earlier WHERE r.id = $3 AND earlier.id = $2)
         INSERT INTO tools.results
                (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes, session_id)
         SELECT request_id, id, ord, false, '\"done\"', 'sha', 4, session_id
           FROM tools.uses WHERE request_id IN ($1, $2)",
    )
    .bind(first)
    .bind(second)
    .bind(carrier)
    .execute(f.handle.pool())
    .await?;
    let swept = settle_items(&f.handle, &[checked, started], now).await?;
    assert_eq!((swept.written, swept.settled), (2, 0));
    assert_eq!(held(f, checked).await?, open("already_doing", 1));
    assert_eq!(held(f, started).await?, open("opportunity_unclear", 1));
    let came_from: i64 = sqlx::query_scalar(
        "SELECT u.request_id FROM decisions.lesson_receipts g
           JOIN tools.uses u ON u.id = (g.evidence ->> 'tool_use_id')::bigint
          WHERE g.supplied_item_id = $1 AND g.before_supply AND NOT g.action_failed
            AND g.followed IS NULL AND g.applicable IS NULL",
    )
    .bind(checked)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(came_from, second, "only the action from this turn counts");
    Ok(())
}
