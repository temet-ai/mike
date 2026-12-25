use super::tests::Fixture;

const QUOTING_REQUEST: i64 = 1_294_502;

async fn quoting_request(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO requests.requests
                (id, session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id, author_kind_id)
         OVERRIDING SYSTEM VALUE
         SELECT $2, r.session_id, r.project_id, r.method_id, r.path, r.is_streaming, r.message_count,
                r.is_tool_loop, r.status_id, r.params, r.last_user_message, r.human_prompt, r.turn_type_id, r.turn_origin_id, r.author_kind_id
           FROM requests.requests r WHERE r.id = $1",
    )
    .bind(f.requests[0])
    .bind(QUOTING_REQUEST)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn topic_row(f: &Fixture, id: i64, request: i64, topic: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.supplied_items
                (id, session_id, request_id, item_kind, topic, route, chance, item_text)
         OVERRIDING SYSTEM VALUE
         SELECT $1, s.id, $2, 'topic', $3, 'tether', 1.0, 'a topic line'
           FROM sessions.sessions s WHERE s.session_uuid = $4",
    )
    .bind(id)
    .bind(request)
    .bind(topic)
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text)
         VALUES ($1, 'not_applicable', 'r', 'm', 'i')",
    )
    .bind(id)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn quoted_topics_migration_removes_only_the_named_rows_with_their_verdicts()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    quoting_request(&f).await?;
    let (quoting, other) = (QUOTING_REQUEST, f.requests[1]);
    topic_row(&f, 22195, quoting, "shared:operator-relayed-mail").await?;
    topic_row(&f, 22202, quoting, "wright").await?;
    topic_row(&f, 22196, other, "deploy").await?;
    topic_row(&f, 22197, quoting, "tests").await?;
    topic_row(&f, 22270, quoting, "issue-to-merge-pipeline").await?;

    // mike-keep: rust-sql-from-string include_str! puts the migration file in at compile time, and raw_sql is needed because it holds several statements
    sqlx::raw_sql(include_str!(
        "../../../../../mike-base/src/store/persistence/migrations/20261231229500_topics_quoted_in_a_tool_result.sql"
    ))
    .execute(f.handle.pool())
    .await?;

    let rows: Vec<i64> = sqlx::query_scalar("SELECT id FROM memory.supplied_items ORDER BY id")
        .fetch_all(f.handle.pool())
        .await?;
    let judged: Vec<i64> = sqlx::query_scalar(
        "SELECT supplied_item_id FROM memory.supplied_item_verdicts ORDER BY supplied_item_id",
    )
    .fetch_all(f.handle.pool())
    .await?;
    assert_eq!(rows, [22196, 22197, 22270]);
    assert_eq!(judged, rows);
    Ok(())
}
