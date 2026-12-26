use chrono::{DateTime, Duration, SubsecRound, Utc};
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use uuid::Uuid;

use super::turn_ends::TurnEnd;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const SENTINEL: &str = r#"{"table":"sentinel"}"#;

async fn turn_ends_heard(
    listener: &mut PgListener,
    pool: &PgPool,
    session: Uuid,
) -> anyhow::Result<usize> {
    sqlx::query("SELECT pg_notify('proxy.row_changed', $1)")
        .bind(SENTINEL)
        .execute(pool)
        .await?;
    let mut heard = 0;
    loop {
        let notice = listener.recv().await?;
        if notice.payload() == SENTINEL {
            return Ok(heard);
        }
        let payload: serde_json::Value = serde_json::from_str(notice.payload())?;
        if payload["table"] == "session_turn_ends" {
            assert_eq!(payload["session_id"], session.to_string());
            heard += 1;
        }
    }
}

fn end(at: DateTime<Utc>) -> TurnEnd {
    TurnEnd {
        at,
        outcome: Some("answer".to_owned()),
        duration_ms: Some(1_000),
    }
}

async fn stored(pool: &PgPool, session: Uuid) -> anyhow::Result<DateTime<Utc>> {
    Ok(sqlx::query_scalar(
        "SELECT e.ended_at FROM state.session_turn_ends e
           JOIN sessions.sessions s ON s.id = e.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

#[tokio::test]
async fn record_turn_end_keeps_the_newest_and_tells_each_once() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let mut listener = PgListener::connect(&db.database_url).await?;
    listener.listen("proxy.row_changed").await?;
    let session = Uuid::new_v4();
    let newest = (Utc::now() - Duration::minutes(1)).trunc_subsecs(3);

    handle
        .record_turn_end(session, end(newest - Duration::minutes(5)))
        .await?;
    handle.record_turn_end(session, end(newest)).await?;
    assert_eq!(
        turn_ends_heard(&mut listener, handle.pool(), session).await?,
        2
    );

    handle.record_turn_end(session, end(newest)).await?;
    handle
        .record_turn_end(session, end(newest - Duration::minutes(2)))
        .await?;
    assert_eq!(
        turn_ends_heard(&mut listener, handle.pool(), session).await?,
        0
    );
    assert_eq!(stored(handle.pool(), session).await?, newest);

    handle
        .record_turn_end(session, end(Utc::now() + Duration::hours(1)))
        .await?;
    assert!(stored(handle.pool(), session).await? < Utc::now() + Duration::minutes(2));
    db.cleanup().await
}
