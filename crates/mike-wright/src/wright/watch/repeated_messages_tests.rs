use uuid::Uuid;

use super::fixtures_tests::Db;

const CHECK: &str = "repeated_messages";

const FIRST_REQUEST_INDEX: &str = "using idx_request_messages_message_request on messages rm";

async fn store(db: &Db, request: i64, ord: i32, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH stored AS (
             INSERT INTO messages.messages (message_sha256, body, byte_size, role_id)
             SELECT md5($2), jsonb_build_object('role', 'user', 'content', $2), length($2), r.id
               FROM messages.roles r WHERE r.code = 'user'
             RETURNING id)
         INSERT INTO requests.messages (request_id, message_id, ord)
         SELECT $1, stored.id, $3 FROM stored
         RETURNING message_id",
    )
    .bind(request)
    .bind(text)
    .bind(ord)
    .fetch_one(db.handle.pool())
    .await?)
}

async fn resend(db: &Db, request: i64, messages: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO requests.messages (request_id, message_id, ord)
         SELECT $1, m.message_id, (m.ord - 1)::int
           FROM unnest($2::bigint[]) WITH ORDINALITY AS m(message_id, ord)",
    )
    .bind(request)
    .bind(messages)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

async fn stored_check(db: &Db) -> anyhow::Result<(String, serde_json::Value)> {
    Ok(
        sqlx::query_as("SELECT query, params FROM wright.checks WHERE name = $1")
            .bind(CHECK)
            .fetch_one(db.handle.pool())
            .await?,
    )
}

async fn link(db: &Db, request: i64, rule: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE requests.requests
            SET predecessor_rule_id = (SELECT id FROM requests.predecessor_rules WHERE code = $2)
          WHERE id = $1",
    )
    .bind(request)
    .bind(rule)
    .execute(db.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn repeated_messages_session_storing_its_messages_again_reports_the_rule()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let first = db.request(session, "10 minutes", "primary").await?;
    let resend = db.request(session, "5 minutes", "primary").await?;
    link(&db, resend, "lane_fallback").await?;
    for n in 0..60 {
        store(&db, first, n, &format!("turn {n}")).await?;
        store(&db, resend, n, &format!("turn {n}")).await?;
    }
    store(&db, resend, 60, "turn 60").await?;

    let findings = db.findings(CHECK).await?;
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].resource, "repeated messages: lane_fallback");
    assert_eq!(findings[0].evidence["repeats"], 60);
    assert_eq!(findings[0].evidence["stored"], 61);
    db.cleanup().await
}

#[tokio::test]
async fn repeated_messages_copies_in_other_sessions_report_nothing() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    for _ in 0..2 {
        let session = db.session(Uuid::new_v4(), "1 minute").await?;
        let request = db.request(session, "5 minutes", "primary").await?;
        link(&db, request, "thread_start").await?;
        for n in 0..60 {
            store(&db, request, n, &format!("opening {n}")).await?;
        }
    }
    assert!(db.findings(CHECK).await?.is_empty());
    db.cleanup().await
}

#[tokio::test]
async fn repeated_messages_resent_by_later_requests_count_only_the_storing_rule()
-> anyhow::Result<()> {
    let db = Db::boot().await?;
    let session = db.session(Uuid::new_v4(), "1 minute").await?;
    let first = db.request(session, "30 minutes", "primary").await?;
    let mut messages = Vec::new();
    for n in 0..60 {
        messages.push(store(&db, first, n, &format!("resent {n}")).await?);
    }
    for minutes in [25, 20, 15, 10, 5] {
        let later = db
            .request(session, &format!("{minutes} minutes"), "primary")
            .await?;
        link(&db, later, "lane_fallback").await?;
        resend(&db, later, &messages).await?;
    }
    assert!(db.findings(CHECK).await?.is_empty());
    db.cleanup().await
}

#[tokio::test]
async fn repeated_messages_reads_one_bridge_entry_per_message() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (query, params) = stored_check(&db).await?;
    let mut tx = db.handle.pool().begin().await?;
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SET LOCAL enable_bitmapscan = off")
        .execute(&mut *tx)
        .await?;
    // mike-keep: rust-sql-from-string the text is the check's own query from wright.checks, which the watch probe runs the same way (bounded.rs); the test explains that stored text, so it cannot be a literal
    let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN {query}")))
        .bind(params)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    let scan = plan
        .iter()
        .position(|line| line.contains(FIRST_REQUEST_INDEX))
        .ok_or_else(|| {
            anyhow::anyhow!("bridge not read by its first entry:\n{}", plan.join("\n"))
        })?;
    assert!(
        scan > 0 && plan[scan - 1].trim_start().starts_with("->  Limit"),
        "bridge read is not limited to one entry per message:\n{}",
        plan.join("\n")
    );
    db.cleanup().await
}
