use chrono::{Duration, Utc};
use serde_json::json;
use uuid::Uuid;

use crate::state_store::MemoKind;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn verdict_ledgers_remain_durable_without_priming_or_hydrating_memo_cache()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("test DB required"))?;
    let persist = db.persist().await?;
    let project = persist.sentinel_project_id().await?;
    let ledger_only = Uuid::new_v4();
    let active = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, kind, first_seen, last_seen)
         SELECT s, $2, 'interactive', now(), now() FROM unnest($1::uuid[]) s",
    )
    .bind([ledger_only, active].as_slice())
    .bind(project)
    .execute(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO state.session_memos (session_uuid, kind, subkey, value)
         VALUES ($1, 'verdict_deferred', '1', $3), ($2, 'verdict_deferred', '2', $3),
                ($1, 'verdict_deferred', 'legacy', $4),
                ($2, 'lesson_decided', '0:1', $5), ($2, 'earlier_prompts', '', $6)",
    )
    .bind(ledger_only)
    .bind(active)
    .bind(json!({"purpose": "history", "outcome": "unsure", "fingerprint": "same"}))
    .bind(json!(Utc::now() + Duration::hours(2)))
    .bind(json!({"decision": "sent"}))
    .bind(json!([{"text": "check the nightly run", "continues": null}]))
    .execute(persist.pool())
    .await?;

    assert!(
        persist
            .load_session_state(ledger_only)
            .await?
            .memos
            .is_empty()
    );
    let loaded = persist.load_session_state(active).await?;
    let mut kinds: Vec<_> = loaded.memos.iter().map(|memo| memo.kind).collect();
    kinds.sort();
    assert_eq!(kinds, [MemoKind::LessonDecided, MemoKind::EarlierPrompts]);
    let boot = persist
        .load_boot_memos(Utc::now() - Duration::minutes(1), 256)
        .await?;
    assert!(!boot.primed.contains(&ledger_only.to_string()));
    assert!(boot.primed.contains(&active.to_string()));
    assert!(
        boot.rows
            .iter()
            .all(|row| row.kind != MemoKind::VerdictDeferred)
    );
    assert!(
        boot.rows
            .iter()
            .any(|row| row.session == active.to_string() && row.kind == MemoKind::LessonDecided)
    );
    let saved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.session_memos
         WHERE session_uuid = ANY($1) AND kind = 'verdict_deferred'",
    )
    .bind([ledger_only, active].as_slice())
    .fetch_one(persist.pool())
    .await?;
    assert_eq!(saved, 3);
    db.cleanup().await
}
