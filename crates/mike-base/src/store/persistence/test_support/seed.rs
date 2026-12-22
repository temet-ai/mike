use sqlx::PgPool;

pub async fn seed_project(pool: &PgPool, project_path: &str) -> anyhow::Result<i64> {
    let project_id: i64 = sqlx::query_scalar!(
        "INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
         VALUES ($1, $1, NOW(), NOW())
         RETURNING id",
        project_path,
    )
    .fetch_one(pool)
    .await?;
    Ok(project_id)
}

pub async fn seed_project_named(
    pool: &PgPool,
    project_path: &str,
    display_name: &str,
) -> anyhow::Result<i64> {
    let project_id = seed_project(pool, project_path).await?;
    sqlx::query("UPDATE projects.projects SET display_name = $2 WHERE id = $1")
        .bind(project_id)
        .bind(display_name)
        .execute(pool)
        .await?;
    Ok(project_id)
}

pub async fn seed_project_seen(
    pool: &PgPool,
    project_path: &str,
    first_seen: chrono::DateTime<chrono::Utc>,
    last_seen: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<i64> {
    let project_id = seed_project(pool, project_path).await?;
    sqlx::query("UPDATE projects.projects SET first_seen = $2, last_seen = $3 WHERE id = $1")
        .bind(project_id)
        .bind(first_seen)
        .bind(last_seen)
        .execute(pool)
        .await?;
    Ok(project_id)
}

pub async fn seed_project_once(pool: &PgPool, project_path: &str) -> anyhow::Result<i64> {
    let project_id: i64 = sqlx::query_scalar(
        "INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
         VALUES ($1, $1, NOW(), NOW())
         ON CONFLICT (project_path) DO UPDATE SET project_path = EXCLUDED.project_path
         RETURNING id",
    )
    .bind(project_path)
    .fetch_one(pool)
    .await?;
    Ok(project_id)
}

pub async fn seed_two_sessions(
    pool: &PgPool,
    session_a: &str,
    session_b: &str,
    project_id: i64,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO sessions.sessions
            (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1::text::uuid, $3, NOW(), NOW()), ($2::text::uuid, $3, NOW(), NOW())",
        session_a,
        session_b,
        project_id,
    )
    .execute(pool)
    .await?;
    Ok(())
}

const TURNS_PER_TRANSACTION: usize = 100;

pub async fn seed_session_turns(
    pool: &PgPool,
    session_id: &str,
    project_id: i64,
    count: i64,
) -> anyhow::Result<()> {
    let request_ids: Vec<i64> = sqlx::query_scalar!(
        "INSERT INTO requests.requests (
            session_id, project_id, method_id, path, is_streaming,
            message_count, is_tool_loop, status_id,
            params,
            last_user_message, human_prompt, turn_type_id, turn_origin_id,
            created_at, completed_at
         )
         SELECT ss.id, $2, rm.id, '/v1/messages', false,
                0, false, rs.id, '{}'::jsonb, '', '', rtt.id, rto.id,
                NOW() + (g.i || ' microseconds')::interval,
                NOW() + (g.i || ' microseconds')::interval
         FROM generate_series(1::bigint, $3::bigint) AS g(i),
              sessions.sessions ss,
              requests.methods rm, requests.statuses rs,
              requests.turn_types rtt, requests.turn_origins rto
         WHERE ss.session_uuid = $1::text::uuid
           AND rm.code = 'POST' AND rs.code = 'complete'
           AND rtt.code = 'user_prompt' AND rto.code = 'primary'
         RETURNING id",
        session_id,
        project_id,
        count,
    )
    .fetch_all(pool)
    .await?;
    anyhow::ensure!(request_ids.len() as i64 == count, "seed sanity");

    let ts_pairs = sqlx::query!(
        "SELECT id, created_at
           FROM requests.requests
          WHERE id = ANY($1)
          ORDER BY id ASC",
        &request_ids,
    )
    .fetch_all(pool)
    .await?;
    anyhow::ensure!(ts_pairs.len() as i64 == count, "ts pair sanity");

    let turns: Vec<(i64, chrono::DateTime<chrono::Utc>)> = ts_pairs
        .into_iter()
        .map(|row| (row.id, row.created_at))
        .collect();
    for batch in turns.chunks(TURNS_PER_TRANSACTION) {
        insert_turns(pool, session_id, project_id, batch).await?;
    }
    Ok(())
}

async fn insert_turns(
    pool: &PgPool,
    session_id: &str,
    project_id: i64,
    turns: &[(i64, chrono::DateTime<chrono::Utc>)],
) -> anyhow::Result<()> {
    let (ids, tss): (Vec<i64>, Vec<chrono::DateTime<chrono::Utc>>) = turns.iter().copied().unzip();
    sqlx::query!(
        "INSERT INTO memory.operator_turns (
            session_id, project_id,
            start_request_id, end_request_id,
            outcome_id, classified_at, closed_at, created_at
         )
         SELECT ss.id, $2, u.rid, u.rid, tot.id, NOW(), NOW(), u.rts
         FROM UNNEST($3::bigint[], $4::timestamptz[]) AS u(rid, rts),
              sessions.sessions ss,
              memory.turn_outcomes tot
         WHERE ss.session_uuid = $1::text::uuid
           AND tot.code = 'unknown'",
        session_id,
        project_id,
        &ids,
        &tss,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn seed_captured_request(
    pool: &PgPool,
    session_uuid: &str,
    project_id: i64,
    turn_origin_code: &str,
    request_body: &[u8],
) -> anyhow::Result<i64> {
    let session_id: i64 = sqlx::query_scalar!(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1::text::uuid, $2, NOW(), NOW())
         RETURNING id",
        session_uuid,
        project_id,
    )
    .fetch_one(pool)
    .await?;

    let request_id: i64 = sqlx::query_scalar!(
        "INSERT INTO requests.requests (
             session_id, project_id, method_id, path, is_streaming,
             message_count, is_tool_loop, status_id,
             params, last_user_message, human_prompt, turn_type_id,
             turn_origin_id, request_body, created_at, completed_at
         )
         SELECT $1, $2, rm.id, '/v1/messages', false,
                1, false, rs.id, '{}'::jsonb, '', '', rtt.id, rto.id,
                $3, NOW(), NOW()
           FROM requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = $4
          RETURNING id",
        session_id,
        project_id,
        request_body,
        turn_origin_code,
    )
    .fetch_one(pool)
    .await?;

    Ok(request_id)
}

pub async fn request_row_count(pool: &PgPool, session_id: &str) -> anyhow::Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "count!"
           FROM requests.requests r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1::text::uuid"#,
        session_id,
    )
    .fetch_one(pool)
    .await?;
    Ok(count)
}

pub async fn pin_session_row(pool: &PgPool, session_id: &str) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE sessions.sessions SET pinned = true WHERE session_uuid = $1::text::uuid",
        session_id,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn pin_project_for_session(pool: &PgPool, session_id: &str) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE projects.projects SET pinned = true
         WHERE id IN (
             SELECT project_id FROM sessions.sessions WHERE session_uuid = $1::text::uuid
         )",
        session_id,
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn session_pinned(pool: &PgPool, session_id: &str) -> anyhow::Result<bool> {
    let pinned = sqlx::query_scalar!(
        "SELECT pinned FROM sessions.sessions WHERE session_uuid = $1::text::uuid",
        session_id,
    )
    .fetch_one(pool)
    .await?;
    Ok(pinned)
}

pub async fn seed_machine(pool: &PgPool, machine: uuid::Uuid) -> anyhow::Result<uuid::Uuid> {
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name)
         VALUES ($1, 'test-' || $1::uuid::text, 'test-' || $1::uuid::text)
         ON CONFLICT DO NOTHING",
    )
    .bind(machine)
    .execute(pool)
    .await?;
    Ok(machine)
}

pub async fn seed_named_machine(
    pool: &PgPool,
    machine: uuid::Uuid,
    name: &str,
) -> anyhow::Result<uuid::Uuid> {
    sqlx::query(
        "INSERT INTO projects.machines (machine_uuid, name, host_name) VALUES ($1, $2, $2)
         ON CONFLICT (machine_uuid) DO NOTHING",
    )
    .bind(machine)
    .bind(name)
    .execute(pool)
    .await?;
    Ok(machine)
}
