use crate::db_helpers;
use crate::upstream;

use serde_json::{Value, json};
use sqlx::PgPool;

const BLOCK: &str =
    "<system-reminder source=\"e2e-held-block\">\nthe same block\n</system-reminder>";

fn user_turn(text: &str) -> Value {
    json!({"role": "user", "content": [{"type": "text", "text": text}]})
}

fn root_body() -> Value {
    json!({
        "model": "claude-sonnet-4-20250514",
        "max_tokens": 1024,
        "messages": [user_turn(&format!("hi\n{BLOCK}"))],
    })
}

fn continue_body() -> Value {
    json!({
        "model": "claude-sonnet-4-20250514",
        "max_tokens": 1024,
        "thread": {"type": "continue", "previous_message_id": "msg_held"},
        "messages": [user_turn(&format!("next\n{BLOCK}"))],
    })
}

async fn send(proxy_url: &str, session_id: &str, body: &Value) -> anyhow::Result<()> {
    let resp = reqwest::Client::new()
        .post(format!("{proxy_url}/v1/messages"))
        .header("x-claude-code-session-id", session_id)
        .header("content-type", "application/json")
        .json(body)
        .send()
        .await?;
    anyhow::ensure!(
        resp.status().is_success(),
        "proxy answered {}",
        resp.status()
    );
    let _ = resp.bytes().await?;
    Ok(())
}

type BlockRow = (i64, i64, String, Option<i64>, Option<i64>);

async fn wait_for_rows(
    pool: &PgPool,
    session_id: &str,
    want: usize,
) -> anyhow::Result<Vec<BlockRow>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let rows: Vec<BlockRow> = sqlx::query_as(
            "SELECT b.request_id, b.root_request_id, b.carrier, b.repeat_of_request_id, r.id
               FROM requests.injected_blocks b
               LEFT JOIN requests.requests r ON r.id = b.request_id
              WHERE b.session_uuid = $1::uuid AND b.source = 'e2e-held-block'
              ORDER BY b.id",
        )
        .bind(session_id)
        .fetch_all(pool)
        .await?;
        if rows.len() >= want {
            return Ok(rows);
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {want} injected_blocks rows, have {}",
            rows.len()
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

async fn captured_ids(pool: &PgPool, session_id: &str) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT r.id FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1::uuid
          ORDER BY r.id",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await?)
}

async fn manifest_repeat(pool: &PgPool, request_id: i64) -> anyhow::Result<Option<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT s->'resolved_parameters'
           FROM requests.requests r,
                jsonb_array_elements(r.transformation_manifest::jsonb->'stages') s
          WHERE r.id = $1 AND s->>'stage' = 'held_blocks'
            AND s->>'reason_code' = 'injection_repeat'",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?)
}

#[tokio::test]
async fn injected_blocks_rows_carry_the_captured_request_ids() -> anyhow::Result<()> {
    let upstream = upstream::canned_json_upstream("msg_held").await;
    let Some(proxy) = db_helpers::start_proxy_with_db(&upstream.uri()).await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping injected_blocks id test");
        return Ok(());
    };
    let (proxy_url, _inspect_url, shutdown, pool, test_db) = proxy.into_parts();
    let session_id = uuid::Uuid::new_v4().to_string();

    send(&proxy_url, &session_id, &root_body()).await?;
    wait_for_rows(&pool, &session_id, 1).await?;
    send(&proxy_url, &session_id, &continue_body()).await?;
    let rows = wait_for_rows(&pool, &session_id, 2).await?;

    let ids = captured_ids(&pool, &session_id).await?;
    let [root, next] = ids[..] else {
        anyhow::bail!("expected two captured requests, got {ids:?}");
    };
    assert_eq!(
        rows,
        [
            (root, root, "client".to_owned(), None, Some(root)),
            (next, root, "client".to_owned(), Some(root), Some(next)),
        ],
        "every id names a requests.requests row of the session"
    );
    let repeat = manifest_repeat(&pool, next)
        .await?
        .ok_or_else(|| anyhow::anyhow!("the repeat is not in the manifest"))?;
    assert_eq!(repeat["root_request_id"], json!(root));
    assert_eq!(repeat["blocks"][0]["repeat_of_request_id"], json!(root));

    shutdown.cancel();
    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}
