use serde_json::{Value, json};
use sqlx::PgPool;

use super::detect::judge;
use super::store::candidates;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

fn pass(kind: &str, input: i64, read: i64, written: i64) -> Value {
    json!({
        "type": kind, "input_tokens": input, "output_tokens": 100,
        "cache_read_input_tokens": read, "cache_creation_input_tokens": written,
    })
}

fn answer(passes: &[Value]) -> Value {
    let sum = |key: &str| -> i64 {
        passes
            .iter()
            .filter(|pass| pass["type"] == "message")
            .filter_map(|pass| pass[key].as_i64())
            .sum()
    };
    json!({
        "input_tokens": sum("input_tokens"),
        "output_tokens": sum("output_tokens"),
        "cache_read_input_tokens": sum("cache_read_input_tokens"),
        "cache_creation_input_tokens": sum("cache_creation_input_tokens"),
        "cache_creation": {"ephemeral_1h_input_tokens": 12_483, "ephemeral_5m_input_tokens": 0},
        "iterations": passes,
    })
}

async fn answered(
    pool: &PgPool,
    session: i64,
    minutes_ago: i32,
    usage: &Value,
) -> anyhow::Result<i64> {
    let request: i64 = sqlx::query_scalar(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop, status_id,
             params, last_user_message, human_prompt, turn_type_id, turn_origin_id, model,
             created_at)
         SELECT $1, (SELECT project_id FROM sessions.sessions WHERE id = $1), rm.id, '/v1/messages', true, 1, false, rs.id, '{}'::jsonb, '', '', rtt.id,
                rto.id, 'claude-opus-5-6', now() - make_interval(mins => $2)
           FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                requests.turn_origins rto
          WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
            AND rto.code = 'primary'
         RETURNING id",
    )
    .bind(session)
    .bind(minutes_ago)
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO responses.responses (request_id, response_status, token_usage, completed_at)
         VALUES ($1, 200, $2, now() - make_interval(mins => $3))",
    )
    .bind(request)
    .bind(usage)
    .bind(minutes_ago)
    .execute(pool)
    .await?;
    Ok(request)
}

#[tokio::test]
async fn an_answer_of_two_passes_has_the_context_of_its_last_and_leaves_no_false_break()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = db.persist().await?;
    let pool = handle.pool();
    let project = seed_project(pool, "/nonexistent/checkouts/two-passes").await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions(session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, now(), now()) RETURNING id",
    )
    .bind(project)
    .fetch_one(pool)
    .await?;
    let two = answer(&[
        pass("message", 2, 392_941, 12_483),
        pass("advisor_message", 198_278, 0, 0),
        pass("message", 2, 405_424, 271),
    ]);
    let doubled = answered(pool, session, 3, &two).await?;
    let whole = answer(&[pass("message", 2, 405_424, 14_069)]);
    let after = answered(pool, session, 2, &whole).await?;
    let lost = answer(&[
        pass("message", 2, 20_000, 399_495),
        pass("message", 2, 419_495, 300),
    ]);
    let broken = answered(pool, session, 1, &lost).await?;

    let facts: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT request_id, context_tokens, cache_read_input_tokens
           FROM runtime.model_call_facts WHERE session_id = $1 ORDER BY id",
    )
    .bind(session)
    .fetch_all(pool)
    .await?;
    assert_eq!(
        facts,
        [
            (doubled, 405_697, 798_365),
            (after, 419_495, 405_424),
            (broken, 419_797, 439_495)
        ],
        "context is the last pass, and the figure cost is worked out from is the sum"
    );

    let breaks: Vec<(i64, i64, i64)> = candidates(pool, 0, i64::MAX)
        .await?
        .iter()
        .filter_map(|c| judge(c).map(|v| (c.request_id, v.expected_read, v.cache_read)))
        .collect();
    assert_eq!(
        breaks,
        [(broken, 419_493, 20_000)],
        "the request that read its whole prefix is no break, and the one that did not still is"
    );
    db.cleanup().await
}
