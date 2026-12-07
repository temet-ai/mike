use uuid::Uuid;

use crate::held_blocks::{BlockKey, Carrier, Delivered, RequestRef};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn delivered(source: &str, sha: &str, carrier: Carrier, repeat_of: Option<u64>) -> Delivered {
    Delivered {
        key: BlockKey {
            source: source.to_owned(),
            sha256: sha.to_owned(),
        },
        carrier,
        repeat_of: repeat_of.map(RequestRef::Captured),
    }
}

#[tokio::test]
async fn latest_held_blocks_reads_only_the_newest_root() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let session = Uuid::new_v4();
    handle
        .record_injected_blocks(
            session,
            10,
            10,
            &[delivered("a", "1", Carrier::Proxy, None)],
        )
        .await?;
    handle
        .record_injected_blocks(
            session,
            60,
            60,
            &[
                delivered("b", "2", Carrier::Client, None),
                delivered("b", "2", Carrier::Proxy, Some(60)),
            ],
        )
        .await?;
    let Some(rows) = handle.latest_held_blocks(session).await? else {
        anyhow::bail!("no held rows for the session");
    };
    assert_eq!(rows.root, 60);
    assert_eq!(rows.held.len(), 1);
    assert_eq!(rows.held[0].0.source, "b");
    assert_eq!(rows.held[0].1, 60);
    db.cleanup().await
}

#[tokio::test]
async fn latest_held_blocks_for_an_unseen_session_is_none() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    assert!(handle.latest_held_blocks(Uuid::new_v4()).await?.is_none());
    db.cleanup().await
}

#[tokio::test]
async fn load_held_blocks_rebuilds_the_record_after_a_restart() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let session = Uuid::new_v4();
    let id = session.to_string();
    let block = "<system-reminder source=\"proxy-workspace-briefing\">\nroster\n</system-reminder>";
    let key = crate::held_blocks::scan::blocks_in(block)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("the block has no key"))?;
    handle
        .record_injected_blocks(
            session,
            70,
            70,
            &[Delivered {
                key,
                carrier: Carrier::Client,
                repeat_of: None,
            }],
        )
        .await?;
    crate::held_blocks::forget(&id);
    assert_eq!(crate::held_blocks::holds_text(&id, block), None);
    assert!(handle.load_held_blocks(&id).await?);
    assert_eq!(crate::held_blocks::holds_text(&id, block), Some(true));
    assert_eq!(
        crate::held_blocks::root(&id),
        Some(RequestRef::Captured(70))
    );
    crate::held_blocks::forget(&id);
    db.cleanup().await
}

#[tokio::test]
async fn recent_held_blocks_reads_each_sessions_newest_root_without_missed_rows()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let since = chrono::Utc::now() - chrono::Duration::hours(24);
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    handle
        .record_injected_blocks(first, 10, 10, &[delivered("a", "1", Carrier::Proxy, None)])
        .await?;
    handle
        .record_injected_blocks(
            first,
            20,
            20,
            &[
                delivered("b", "2", Carrier::Proxy, None),
                delivered("a", "1", Carrier::Missed, Some(10)),
            ],
        )
        .await?;
    handle
        .record_injected_blocks(
            second,
            30,
            30,
            &[delivered("c", "3", Carrier::Client, None)],
        )
        .await?;
    let rows = handle.recent_held_blocks(since).await?;
    let of = |session: Uuid| rows.iter().find(|(s, _)| *s == session).map(|(_, r)| r);
    let first_rows = of(first).ok_or_else(|| anyhow::anyhow!("first session missing"))?;
    assert_eq!(first_rows.root, 20);
    let sources: Vec<&str> = first_rows
        .held
        .iter()
        .map(|(k, _)| k.source.as_str())
        .collect();
    assert_eq!(sources, ["b"]);
    let second_rows = of(second).ok_or_else(|| anyhow::anyhow!("second session missing"))?;
    assert_eq!(second_rows.root, 30);
    assert!(
        handle
            .recent_held_blocks(chrono::Utc::now() + chrono::Duration::hours(1))
            .await?
            .is_empty()
    );
    db.cleanup().await
}
