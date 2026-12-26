use mike::store::persistence::test_support;

pub(super) async fn supply_in_sessions(
    pool: &sqlx::PgPool,
    project_id: i64,
    lesson_id: i64,
    verdicts: &[&str],
) -> anyhow::Result<()> {
    let mut requests = Vec::with_capacity(verdicts.len());
    for _ in verdicts {
        let session = uuid::Uuid::new_v4().to_string();
        requests.push(
            test_support::seed_captured_request(pool, &session, project_id, "primary", b"{}")
                .await?,
        );
    }
    sqlx::query(
        "WITH given AS (
             SELECT * FROM unnest($1::bigint[], $2::text[]) AS g(request_id, verdict)),
         items AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, score, chance, item_text)
             SELECT r.session_id, r.id, 'lesson', l.id, 'proxy', 1.0, 1.0, l.text
               FROM given g JOIN requests.requests r ON r.id = g.request_id
               JOIN memory.lessons l ON l.id = $3
             RETURNING id, request_id)
         INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, available_at, writer, source, source_key,
                 exposed_at)
         SELECT i.id, 1,
                CASE g.verdict WHEN 'corrected_anyway' THEN 'ignored' WHEN 'came_back' THEN 'used'
                               ELSE g.verdict END,
                now(), 'session', 'lesson_action_v1', 'tool:' || i.id, now()
           FROM items i JOIN given g USING (request_id)",
    )
    .bind(&requests)
    .bind(verdicts)
    .bind(lesson_id)
    .execute(pool)
    .await?;
    let corrected: Vec<i64> = requests
        .into_iter()
        .zip(verdicts)
        .filter(|(_, verdict)| ["corrected_anyway", "came_back"].contains(verdict))
        .map(|(request, _)| request)
        .collect();
    let items: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM memory.supplied_items WHERE lesson_id = $1 AND request_id = ANY($2)",
    )
    .bind(lesson_id)
    .bind(&corrected)
    .fetch_all(pool)
    .await?;
    test_support::seed_corrections(pool, &items).await?;
    Ok(())
}

pub(super) async fn retired(
    pool: &sqlx::PgPool,
    lesson_id: i64,
) -> anyhow::Result<(Option<String>, Option<String>, Option<i64>)> {
    Ok(sqlx::query_as(
        "SELECT retired_kind, retired_reason, retired_by_lesson_id FROM memory.lessons WHERE id = $1",
    )
    .bind(lesson_id)
    .fetch_one(pool)
    .await?)
}
