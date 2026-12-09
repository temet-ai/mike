use sqlx::PgPool;
use sqlx::postgres::PgDatabaseError;
use uuid::Uuid;

use super::kind_rows::{class_row, kind, kind_of};
use super::test_rows::{HOUR, register, session};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDb, TestDbHandle};

const LAST_CHANGE_A_VERSION: i64 = 20_261_213_100_011;
const B_MIGRATION_G: &str = include_str!("release_pairs/b_migration_g.sql");
const C_DROPS: &str = include_str!("release_pairs/c_drops.sql");
const TURN_FACTS_UPSERT: &str =
    include_str!("../../../../../mike-features/src/store/persistence/turn_facts/upsert.sql");
const RESOLVE_RECIPIENTS: &str =
    include_str!("../../../../../mike-launch/src/store/persistence/mailbox/resolve_recipients.sql");
const C_DEPENDENTS: &[&str] = &[
    "turn_population_v",
    "trg_turn_facts_semantic_turn_sources_inserted",
    "trg_turn_facts_semantic_turn_sources_reclassified",
    "trg_rc_channels_row_changed_update",
    "seat_memory",
];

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
    class_row(pool, old, sentinel, "synthetic", "probe").await?;
    let recipient = Uuid::new_v4();
    let recipient_id = register(handle, recipient).await?;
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

async fn null_kind_count(pool: &PgPool, session_id: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM sessions.sessions s
          WHERE s.id = $1
            AND (s.kind IS NULL OR s.kind_rule = 'none')
            AND EXISTS (SELECT 1 FROM memory.turn_facts tf
                         WHERE tf.session_id = s.id
                           AND (s.kind IS NULL OR tf.session_class_rule <> 'none'))",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await?)
}

async fn upsert_turn_facts(pool: &PgPool, session_id: i64, builder: &str) -> anyhow::Result<()> {
    let payload: serde_json::Value = sqlx::query_scalar(
        "SELECT jsonb_agg(to_jsonb(tf) || jsonb_build_object(
                    'built_at', tf.built_at + interval '1 minute',
                    'builder_version', $2::text,
                    'session_class', 'operator',
                    'session_class_rule', 'none'))
           FROM memory.turn_facts tf
          WHERE tf.session_id = $1",
    )
    .bind(session_id)
    .bind(builder)
    .fetch_one(pool)
    .await?;
    let written = sqlx::query(sqlx::AssertSqlSafe(TURN_FACTS_UPSERT))
        .bind(payload)
        .fetch_all(pool)
        .await?;
    assert_eq!(written.len(), 1, "{builder}: the upsert rewrites the turn");
    let class: (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT session_class, session_class_rule FROM memory.turn_facts
          WHERE session_id = $1 AND builder_version = $2",
    )
    .bind(session_id)
    .bind(builder)
    .fetch_one(pool)
    .await?;
    assert_eq!(class, kind("synthetic", "legacy_class"), "{builder}");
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

async fn apply_fixture(pool: &PgPool, sql: &'static str) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::raw_sql(sql).execute(&mut *tx).await?;
    tx.commit().await
}

fn names_a_dependent(error: &sqlx::Error) -> bool {
    let Some(db) = error.as_database_error() else {
        return false;
    };
    let detail = db
        .try_downcast_ref::<PgDatabaseError>()
        .and_then(PgDatabaseError::detail)
        .unwrap_or_default();
    let text = format!("{} {detail}", db.message());
    C_DEPENDENTS.iter().any(|name| text.contains(name))
}

async fn change_a(handle: &PersistHandle, seeded: &Seeded) -> anyhow::Result<()> {
    let pool = handle.pool();
    assert_eq!(null_kind_count(pool, seeded.old).await?, 1);
    handle.sweep_session_state().await?;
    assert_eq!(
        kind_of(pool, seeded.old).await?,
        kind("print", "legacy_class")
    );
    assert_eq!(null_kind_count(pool, seeded.old).await?, 0);
    upsert_turn_facts(pool, seeded.old, "pair-a").await?;
    read_lifecycle_and_mail(pool, seeded).await
}

async fn change_b(handle: &PersistHandle, seeded: &Seeded) -> anyhow::Result<()> {
    let pool = handle.pool();
    apply_fixture(pool, B_MIGRATION_G).await?;
    upsert_turn_facts(pool, seeded.old, "pair-b").await?;
    read_lifecycle_and_mail(pool, seeded).await
}

async fn change_c_is_blocked(handle: &PersistHandle) -> anyhow::Result<()> {
    let Err(error) = apply_fixture(handle.pool(), C_DROPS).await else {
        anyhow::bail!("change C's drops applied while change A's dependents still name them");
    };
    assert!(names_a_dependent(&error), "{error:?}");
    Ok(())
}

async fn migrated_to_change_a() -> anyhow::Result<Option<TestDbHandle>> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    test_db
        .acquire_at_version(LAST_CHANGE_A_VERSION)
        .await
        .map(Some)
}

#[tokio::test]
async fn release_schema_pairs() -> anyhow::Result<()> {
    let Some(db) = migrated_to_change_a().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let seeded = seed(&handle).await?;
    change_a(&handle, &seeded).await?;
    change_b(&handle, &seeded).await?;
    change_c_is_blocked(&handle).await?;
    handle.pool().close().await;
    db.cleanup().await
}
