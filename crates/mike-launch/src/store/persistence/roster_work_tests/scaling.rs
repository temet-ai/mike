use serde_json::Value;

use super::*;

async fn add_inactive(fx: &Fixture, count: i32) -> anyhow::Result<()> {
    sqlx::query!(
        "WITH inserted AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
             SELECT gen_random_uuid(), $1, now() - interval '30 days', now() - interval '30 days',
                    'interactive', 'entrypoint_cli' FROM generate_series(1, $2::int) RETURNING id
         )
         INSERT INTO state.session_work (session_id, actor_kind, actor_instance, purpose,
             due_at, status, processed_generation, input_closed_at)
         SELECT id, 'roster_side_call', 'default', 'identity', now() - interval '30 days',
                'waiting', 1, now() - interval '30 days' FROM inserted",
        fx.project, count,
    ).execute(fx.persist.pool()).await?;
    sqlx::query("ANALYZE state.session_work")
        .execute(fx.persist.pool())
        .await?;
    Ok(())
}

async fn claim_plan(fx: &Fixture) -> anyhow::Result<Value> {
    let statement = concat!(
        "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) ",
        include_str!("../roster_claim.sql")
    );
    let kinds: Vec<&str> = WINDOW.kinds.iter().map(|kind| kind.as_str()).collect();
    let mut tx = fx.persist.pool().begin().await?;
    let plan: Value = sqlx::query_scalar(statement)
        .bind(WINDOW.lookback_hours)
        .bind(WINDOW.settle_secs)
        .bind(WINDOW.min_gap_minutes)
        .bind(1_i64)
        .bind(kinds)
        .bind(fx.executor.machine)
        .bind(fx.executor.boot_id)
        .bind(i64::MAX)
        .bind(crate::session_state::actors::UNCOUNTED_ACTORS)
        .fetch_one(&mut *tx)
        .await?;
    tx.rollback().await?;
    Ok(plan)
}

fn work_rows(plan: &Value) -> u64 {
    match plan {
        Value::Array(values) => values.iter().map(work_rows).sum(),
        Value::Object(map) => {
            let own = if map.get("Relation Name").and_then(Value::as_str) == Some("session_work") {
                let visited = [
                    "Actual Rows",
                    "Rows Removed by Filter",
                    "Rows Removed by Index Recheck",
                ]
                .iter()
                .filter_map(|key| map.get(*key).and_then(Value::as_f64))
                .sum::<f64>();
                (visited
                    * map
                        .get("Actual Loops")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0))
                .ceil() as u64
            } else {
                0
            };
            own + map.values().map(work_rows).sum::<u64>()
        }
        _ => 0,
    }
}

fn bounded_selection(plan: &Value) -> bool {
    match plan {
        Value::Array(values) => values.iter().any(bounded_selection),
        Value::Object(map) => {
            let bound = match plan["Index Name"].as_str() {
                Some("session_work_due" | "session_actor_due") => "due_at",
                Some("session_work_input_age") => "input_closed_at",
                _ => return map.values().any(bounded_selection),
            };
            plan["Index Cond"].as_str().is_some_and(|condition| {
                condition.contains("actor_kind") && condition.contains(bound)
            })
        }
        _ => false,
    }
}

#[tokio::test]
async fn roster_claim_ten_times_inactive_work_keeps_due_selection_bounded() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    fx.session("interactive").await?;
    add_inactive(&fx, 100).await?;
    let before = claim_plan(&fx).await?;
    add_inactive(&fx, 900).await?;
    let after = claim_plan(&fx).await?;
    assert!(
        work_rows(&after) <= work_rows(&before) + 4,
        "before={before}; after={after}"
    );
    assert!(bounded_selection(&after), "{after}");
    assert!((1..=8).contains(&work_rows(&after)), "{after}");
    eprintln!("roster claim with 100 and 1000 inactive subjects: before={before}; after={after}");
    fx.db.cleanup().await
}
