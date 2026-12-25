use super::tests::Fixture;

const TOPIC_REQUEST: i64 = 1_294_502;
const LESSON_REQUEST: i64 = 1_318_732;
const QUOTED_LESSON: i64 = 2246;

async fn quoting_request(f: &Fixture, id: i64) -> anyhow::Result<()> {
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
    .bind(id)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn quoted_lesson(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lessons (id, project_id, kind_id, text, stage_id)
         OVERRIDING SYSTEM VALUE
         SELECT $2, l.project_id, l.kind_id, 'finish it', l.stage_id
           FROM memory.lessons l WHERE l.id = $1",
    )
    .bind(f.lessons[0])
    .bind(QUOTED_LESSON)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

enum Carried<'a> {
    Topic(&'a str),
    Lesson(i64),
}

async fn row(f: &Fixture, id: i64, request: i64, carried: Carried<'_>) -> anyhow::Result<()> {
    let (kind, topic, lesson) = match carried {
        Carried::Topic(topic) => ("topic", Some(topic), None),
        Carried::Lesson(lesson) => ("lesson", None, Some(lesson)),
    };
    sqlx::query(
        "INSERT INTO memory.supplied_items
                (id, session_id, request_id, item_kind, topic, lesson_id, route, chance, item_text)
         OVERRIDING SYSTEM VALUE
         SELECT $1, s.id, $2, $3, $4, $5, 'tether', 1.0, 'a line'
           FROM sessions.sessions s WHERE s.session_uuid = $6",
    )
    .bind(id)
    .bind(request)
    .bind(kind)
    .bind(topic)
    .bind(lesson)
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
async fn quoted_supplies_migration_removes_only_the_named_rows_with_their_verdicts()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    quoting_request(&f, TOPIC_REQUEST).await?;
    quoting_request(&f, LESSON_REQUEST).await?;
    quoted_lesson(&f).await?;
    let other = f.requests[1];
    let topic = Carried::Topic;
    row(
        &f,
        22195,
        TOPIC_REQUEST,
        topic("shared:operator-relayed-mail"),
    )
    .await?;
    row(&f, 22202, TOPIC_REQUEST, topic("wright")).await?;
    row(&f, 22196, other, topic("deploy")).await?;
    row(&f, 22197, TOPIC_REQUEST, topic("tests")).await?;
    row(&f, 22270, TOPIC_REQUEST, topic("issue-to-merge-pipeline")).await?;
    row(&f, 22432, LESSON_REQUEST, Carried::Lesson(QUOTED_LESSON)).await?;
    row(&f, 22433, LESSON_REQUEST, Carried::Lesson(QUOTED_LESSON)).await?;
    row(&f, 22434, LESSON_REQUEST, Carried::Lesson(f.lessons[0])).await?;

    // mike-keep: rust-sql-from-string include_str! puts the migration file in at compile time, and raw_sql is needed because it holds several statements
    sqlx::raw_sql(include_str!(
        "../../../../../mike-base/src/store/persistence/migrations/20261231229500_supplies_quoted_in_a_tool_result.sql"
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
    assert_eq!(rows, [22196, 22197, 22270, 22433, 22434]);
    assert_eq!(judged, rows);
    Ok(())
}
