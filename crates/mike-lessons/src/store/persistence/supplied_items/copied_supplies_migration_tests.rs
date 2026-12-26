use serde_json::{Value, json};
use sqlx::PgConnection;

use super::compaction_tests::{judged_items, kept};
use super::copied_history_tests::{fork_of, one_turn};
use super::tests::Fixture;
use crate::lesson_delivery::origin::TETHER_LESSON_PREFIX;

const COPIED_SUPPLIES: &str = include_str!(
    "../../../../../mike-base/src/store/persistence/migrations/20261231230500_copied_lesson_supplies.sql"
);
const TOPIC: &str = "Project memory topic relevant here: deploy.";

fn line(lesson: i64) -> String {
    format!("A note\n{TETHER_LESSON_PREFIX}[lesson:{lesson}] [correction]: a \"rule\"")
}

fn system(texts: &[&str]) -> Value {
    let blocks: Vec<Value> = texts
        .iter()
        .map(|text| json!({"type": "text", "text": text}))
        .collect();
    json!({"role": "system", "content": blocks})
}

fn user() -> Value {
    json!({"role": "user", "content": "a prompt"})
}

fn answer() -> Value {
    json!({"role": "assistant", "content": [{"type": "text", "text": "done"}]})
}

async fn holds(f: &Fixture, request: i64, messages: &[Value]) -> anyhow::Result<()> {
    sqlx::query(
        "WITH sent AS (
             SELECT m.body, (m.ord - 1)::int AS ord
               FROM unnest($2::jsonb[]) WITH ORDINALITY AS m(body, ord)),
         stored AS (
             INSERT INTO messages.messages (message_sha256, body, byte_size, role_id)
             SELECT md5($1 || '/' || sent.ord), sent.body, 1, r.id
               FROM sent JOIN messages.roles r ON r.code = sent.body ->> 'role'
             RETURNING id, message_sha256)
         INSERT INTO requests.messages (request_id, message_id, ord)
         SELECT $1, stored.id, sent.ord
           FROM sent JOIN stored ON stored.message_sha256 = md5($1 || '/' || sent.ord)",
    )
    .bind(request)
    .bind(messages)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn judged(
    f: &Fixture,
    request: i64,
    lesson: Option<i64>,
    score: Option<f64>,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, topic, route, score, chance, item_text)
             SELECT r.session_id, r.id, CASE WHEN $2::bigint IS NULL THEN 'topic' ELSE 'lesson' END,
                    $2, CASE WHEN $2::bigint IS NULL THEN 'deploy' END, 'tether', $3, 1.0, $4
               FROM requests.requests r WHERE r.id = $1
             RETURNING id)
         INSERT INTO memory.supplied_item_verdicts
                (supplied_item_id, verdict, rationale, model, input_text)
         SELECT id, 'ignored', 'test', 'fake', 'input' FROM item
         RETURNING supplied_item_id",
    )
    .bind(request)
    .bind(lesson)
    .bind(score)
    .bind(TOPIC)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn mike_answered(f: &Fixture, request: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.lesson_supply_calls (session_id, route, supplied, reason)
         SELECT session_id, 'mod', 1, 'supplied' FROM requests.requests WHERE id = $1",
    )
    .bind(request)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn migrate(connection: &mut PgConnection) -> anyhow::Result<()> {
    // mike-keep: rust-sql-from-string include_str! puts the migration file in at compile time, and raw_sql is needed because it holds several statements
    sqlx::raw_sql(COPIED_SUPPLIES).execute(connection).await?;
    Ok(())
}

async fn left(connection: &mut PgConnection) -> anyhow::Result<Vec<(i64, bool)>> {
    Ok(sqlx::query_as(
        "SELECT i.id, v.supplied_item_id IS NOT NULL
           FROM memory.supplied_items i
           LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
          ORDER BY i.id",
    )
    .fetch_all(connection)
    .await?)
}

#[tokio::test]
async fn copied_supplies_migration_removes_copies_and_keeps_every_line_mike_sent()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let [sent, other] = f.lessons[..] else {
        anyhow::bail!("two lessons are seeded");
    };
    let (sent_line, other_line) = (line(sent), line(other));
    let copied = system(&[&sent_line, &other_line, TOPIC]);

    let (_, seat) = fork_of(&f, 3).await?;
    one_turn(&f, &seat[..2]).await?;
    holds(&f, seat[0], &[user(), copied.clone(), answer(), user()]).await?;
    holds(&f, seat[1], &[user(), system(&[&sent_line, TOPIC])]).await?;
    judged(&f, seat[0], Some(sent), Some(0.8)).await?;
    judged(&f, seat[0], Some(other), None).await?;
    judged(&f, seat[0], None, None).await?;
    mike_answered(&f, seat[0]).await?;

    let mut stays = vec![
        judged(&f, seat[1], Some(sent), Some(0.8)).await?,
        judged(&f, seat[1], None, None).await?,
    ];

    let (_, fork) = fork_of(&f, 3).await?;
    let both = [user(), copied.clone(), answer(), user(), copied.clone()];
    holds(&f, fork[0], &both).await?;
    stays.push(judged(&f, fork[0], Some(sent), Some(0.8)).await?);
    stays.push(judged(&f, fork[1], Some(other), None).await?);

    let resent = [user(), copied.clone(), answer(), user()];
    let (_, asked) = fork_of(&f, 3).await?;
    one_turn(&f, &asked[..2]).await?;
    holds(&f, asked[0], &[user(), copied]).await?;
    holds(&f, asked[1], &resent).await?;
    holds(&f, asked[2], &resent).await?;
    stays.push(judged(&f, asked[0], Some(sent), Some(0.8)).await?);
    judged(&f, asked[1], Some(sent), Some(0.8)).await?;
    stays.push(judged(&f, asked[2], Some(sent), Some(0.8)).await?);

    let mut connection = f.handle.pool().acquire().await?;
    assert_eq!(left(&mut connection).await?.len(), stays.len() + 4);
    migrate(&mut connection).await?;
    let expected: Vec<(i64, bool)> = stays.into_iter().map(|id| (id, true)).collect();
    assert_eq!(left(&mut connection).await?, expected);
    let verdicts: i64 = sqlx::query_scalar("SELECT count(*) FROM memory.supplied_item_verdicts")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(verdicts, i64::try_from(expected.len())?);
    Ok(())
}

#[tokio::test]
async fn copied_supplies_migration_removes_the_named_rows_and_not_their_neighbours()
-> anyhow::Result<()> {
    const NAMED: [(i64, i64, i64); 8] = [
        (21671, 1_245_089, 2679),
        (21672, 1_245_089, 2969),
        (21673, 1_245_089, 3154),
        (21674, 1_245_089, 3289),
        (22537, 1_320_333, 2246),
        (22538, 1_320_333, 1),
        (22539, 1_320_446, 4101),
        (22540, 1_320_446, 3346),
    ];
    let f = Fixture::boot().await?;
    let mut connection = f.handle.pool().acquire().await?;
    let neighbour = (22541, 1_320_446, 4101);
    judged_items(&mut connection, &f, &[&NAMED[..], &[neighbour]].concat()).await?;
    migrate(&mut connection).await?;
    assert_eq!(kept(&mut connection, &f).await?, [(neighbour.0, true)]);
    Ok(())
}
