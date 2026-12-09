use sqlx::PgPool;
use sqlx::postgres::PgListener;

use super::kind_rows::set_kind;
use super::test_rows::{HOUR, session, uuid_of};
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_project, seed_session_turns,
};

const SENTINEL: &str = r#"{"table":"sentinel"}"#;

async fn turn_facts(
    pool: &PgPool,
    session_id: i64,
    project: i64,
    prompt_kind: &str,
) -> anyhow::Result<i64> {
    let uuid = uuid_of(pool, session_id).await?;
    seed_session_turns(pool, &uuid.to_string(), project, 1).await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
             ended_on_version)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, $2, $2,
                'none_session_settled', 'none_session_settled', 0, 0, false, false,
                'next_prompt', 'none', 'test'
           FROM memory.operator_turns t
          WHERE t.session_id = $1
          ORDER BY t.id DESC
          LIMIT 1
         RETURNING operator_turn_id",
    )
    .bind(session_id)
    .bind(prompt_kind)
    .fetch_one(pool)
    .await?)
}

async fn notices_since(listener: &mut PgListener, pool: &PgPool) -> anyhow::Result<usize> {
    sqlx::query("SELECT pg_notify('proxy.row_changed', $1)")
        .bind(SENTINEL)
        .execute(pool)
        .await?;
    let mut seen = 0;
    loop {
        let notice = listener.recv().await?;
        if notice.payload() == SENTINEL {
            return Ok(seen);
        }
        let payload: serde_json::Value = serde_json::from_str(notice.payload())?;
        if payload["table"] == "semantic_turn_sources" {
            seen += 1;
        }
    }
}

#[tokio::test]
async fn semantic_turn_sources_notice_follows_session_kind() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let pool = PgPool::connect(&db.database_url).await?;
    let project = seed_project(&pool, "/semantic-turn-sources-notice").await?;
    let interactive = session(&pool, project, HOUR).await?;
    let print = session(&pool, project, HOUR).await?;
    let pending = session(&pool, project, HOUR).await?;
    let fresh = session(&pool, project, HOUR).await?;
    set_kind(&pool, interactive, "interactive", "entrypoint_cli").await?;
    set_kind(&pool, print, "print", "entrypoint_sdk").await?;
    let mut listener = PgListener::connect(&db.database_url).await?;
    listener.listen("proxy.row_changed").await?;

    turn_facts(&pool, interactive, project, "genuine").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        1,
        "interactive genuine turn"
    );

    turn_facts(&pool, print, project, "genuine").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        0,
        "print genuine turn"
    );

    let empty = turn_facts(&pool, interactive, project, "empty").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        0,
        "interactive empty turn"
    );
    sqlx::query("UPDATE memory.turn_facts SET prompt_kind = 'genuine' WHERE operator_turn_id = $1")
        .bind(empty)
        .execute(&pool)
        .await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        1,
        "turn reclassified genuine"
    );

    turn_facts(&pool, pending, project, "genuine").await?;
    assert_eq!(notices_since(&mut listener, &pool).await?, 0, "no kind yet");
    set_kind(&pool, pending, "interactive", "flow").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        1,
        "kind became interactive later"
    );
    set_kind(&pool, pending, "unknown", "none").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        0,
        "still the operator class"
    );

    set_kind(&pool, fresh, "interactive", "entrypoint_cli").await?;
    assert_eq!(
        notices_since(&mut listener, &pool).await?,
        0,
        "no genuine turn facts yet"
    );

    pool.close().await;
    db.cleanup().await
}
