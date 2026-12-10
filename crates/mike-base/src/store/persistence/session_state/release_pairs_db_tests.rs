use sqlx::PgPool;
use uuid::Uuid;

use super::kind_rows::{genuine_turn_row, kind, kind_of};
use super::test_rows::{HOUR, register, session};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};
use crate::workspace::RosterScope;

const TURN_FACTS_UPSERT: &str =
    include_str!("../../../../../mike-features/src/store/persistence/turn_facts/upsert.sql");
const RESOLVE_RECIPIENTS: &str =
    include_str!("../../../../../mike-launch/src/store/persistence/mailbox/resolve_recipients.sql");
const TOUCH_CHANNEL: &str = include_str!(
    "../../../../../mike-features/src/store/persistence/remote_control/touch_channel.sql"
);

struct Seeded {
    old: i64,
    recipient: Uuid,
    project: i64,
    name: String,
}

async fn seed(handle: &PersistHandle) -> anyhow::Result<Seeded> {
    let pool = handle.pool();
    let sentinel = handle.sentinel_project_id().await?;
    let old = session(pool, sentinel, 60 * 24 * HOUR).await?;
    genuine_turn_row(pool, old, sentinel).await?;
    let recipient = Uuid::new_v4();
    let recipient_id = register(handle, recipient).await?;
    sqlx::query("UPDATE sessions.sessions SET client_version = '2.1.300' WHERE id = $1")
        .bind(recipient_id)
        .execute(pool)
        .await?;
    let name = format!("pair-{}", recipient.simple());
    let project: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.session_goals (session_id, goal, display_name)
         VALUES ($1, 'release pair', $2)
         RETURNING (SELECT project_id FROM sessions.sessions WHERE id = $1)",
    )
    .bind(recipient_id)
    .bind(&name)
    .fetch_one(pool)
    .await?;
    Ok(Seeded {
        old,
        recipient,
        project,
        name,
    })
}

async fn assert_old_objects_gone(pool: &PgPool) -> anyhow::Result<()> {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT table_schema || '.' || table_name || '.' || column_name
           FROM information_schema.columns
          WHERE (table_schema, table_name, column_name) IN (
                ('memory', 'turn_facts', 'session_class'),
                ('memory', 'turn_facts', 'session_class_rule'),
                ('remote_control', 'channels', 'client_version'))",
    )
    .fetch_all(pool)
    .await?;
    assert!(columns.is_empty(), "old columns still present: {columns:?}");
    let function: Option<String> =
        sqlx::query_scalar("SELECT to_regprocedure('runtime.session_activity(bigint)')::text")
            .fetch_one(pool)
            .await?;
    assert_eq!(
        function, None,
        "runtime.session_activity(bigint) is dropped"
    );
    Ok(())
}

async fn upsert_turn_facts(pool: &PgPool, session_id: i64) -> anyhow::Result<()> {
    let payload: serde_json::Value = sqlx::query_scalar(
        "SELECT jsonb_agg(to_jsonb(tf) || jsonb_build_object(
                    'built_at', tf.built_at + interval '1 minute',
                    'builder_version', 'pair-b'))
           FROM memory.turn_facts tf
          WHERE tf.session_id = $1",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?;
    let written = sqlx::query(sqlx::AssertSqlSafe(TURN_FACTS_UPSERT))
        .bind(payload)
        .fetch_all(pool)
        .await?;
    assert_eq!(written.len(), 1, "the upsert rewrites the turn");
    let queued: bool = sqlx::query_scalar(
        "SELECT t.judge_queued_at IS NOT NULL FROM memory.operator_turns t
          WHERE t.session_id = $1",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?;
    assert!(queued, "an unknown kind is queued for the judge");
    Ok(())
}

async fn read_lifecycle_and_mail(pool: &PgPool, seeded: &Seeded) -> anyhow::Result<()> {
    let (lifecycle, reason): (String, Option<String>) = sqlx::query_as(
        "SELECT lifecycle, ended_reason FROM sessions.session_lifecycle WHERE session_id = $1",
    )
    .bind(seeded.old)
    .fetch_one(pool)
    .await?;
    assert_eq!(
        (lifecycle.as_str(), reason.as_deref()),
        ("ended", Some("lapsed"))
    );
    let recipients: Vec<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(RESOLVE_RECIPIENTS))
        .bind(seeded.project)
        .bind(&seeded.name)
        .bind(Uuid::new_v4())
        .bind("name")
        .fetch_all(pool)
        .await?;
    assert_eq!(recipients, vec![seeded.recipient]);
    Ok(())
}

async fn touch_channel(pool: &PgPool, session: Uuid) -> anyhow::Result<()> {
    let now = chrono::Utc::now();
    let id: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(TOUCH_CHANNEL))
        .bind(format!("cse_pair_{}", session.simple()))
        .bind(None::<String>)
        .bind(None::<i64>)
        .bind(now)
        .bind(Some(now))
        .bind(Some(0_i32))
        .bind(Some(20_i32))
        .bind(Some("idle"))
        .bind(Some(now))
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(Some(session))
        .bind(Some("/srv/session-state-register"))
        .bind(None::<serde_json::Value>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(10_i32)
        .bind(now)
        .fetch_one(pool)
        .await?;
    assert!(id.is_some(), "the touch creates the channel");
    Ok(())
}

async fn read_roster(handle: &PersistHandle, seeded: &Seeded) -> anyhow::Result<()> {
    touch_channel(handle.pool(), seeded.recipient).await?;
    let roster = handle
        .fetch_workspace_roster(seeded.project, RosterScope::Live)
        .await?;
    assert!(
        roster
            .iter()
            .any(|entry| entry.session_uuid == seeded.recipient)
    );
    let channels = handle.fetch_channel_snapshots(&[seeded.recipient]).await?;
    assert_eq!(channels.len(), 1);
    assert_eq!(channels[0].client_version.as_deref(), Some("2.1.300"));
    Ok(())
}

async fn session_state_without_old_objects(
    handle: &PersistHandle,
    seeded: &Seeded,
) -> anyhow::Result<()> {
    let pool = handle.pool();
    assert_old_objects_gone(pool).await?;
    handle.sweep_session_state().await?;
    assert_eq!(kind_of(pool, seeded.old).await?, kind("unknown", "none"));
    upsert_turn_facts(pool, seeded.old).await?;
    read_lifecycle_and_mail(pool, seeded).await?;
    read_roster(handle, seeded).await?;
    read_redefined_objects(pool, seeded).await
}

async fn read_redefined_objects(pool: &PgPool, seeded: &Seeded) -> anyhow::Result<()> {
    let real: Option<bool> = sqlx::query_scalar(
        "SELECT bool_or(is_real) FROM eval.turn_population_v WHERE session_id = $1",
    )
    .bind(seeded.old)
    .fetch_one(pool)
    .await?;
    assert_eq!(
        real,
        Some(true),
        "a genuine turn of an unknown kind is real"
    );
    let seat_items: i64 =
        sqlx::query_scalar("SELECT count(*) FROM memory.seat_memory(ARRAY[$1]::uuid[])")
            .bind(seeded.recipient)
            .fetch_one(pool)
            .await?;
    assert_eq!(seat_items, 0);
    Ok(())
}

async fn migrated_to_head() -> anyhow::Result<Option<TestDbHandle>> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    test_db.acquire_isolated().await.map(Some)
}

#[tokio::test]
async fn release_schema_pairs() -> anyhow::Result<()> {
    let Some(db) = migrated_to_head().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let seeded = seed(&handle).await?;
    session_state_without_old_objects(&handle, &seeded).await?;
    handle.pool().close().await;
    db.cleanup().await
}
