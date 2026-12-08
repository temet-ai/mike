use crate::change_feed::ChangeFeed;
use crate::store::models::RowChangedTable;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::{PersistHandle, test_support};

fn fed(handle: &PersistHandle) -> ChangeFeed {
    let feed = ChangeFeed::new();
    let (_tx, rx) = tokio::sync::broadcast::channel(4);
    crate::change_feed::spawn_change_feed_for_tests(
        &feed,
        Some(handle),
        rx,
        tokio_util::sync::CancellationToken::new(),
        &tokio_util::task::TaskTracker::new(),
    );
    feed
}

async fn pending_wake(handle: &PersistHandle) -> anyhow::Result<i64> {
    let project = test_support::seed_project(
        handle.pool(),
        &format!("/pending-wakes/{}", uuid::Uuid::new_v4()),
    )
    .await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(project)
    .fetch_one(handle.pool())
    .await?;
    Ok(sqlx::query_scalar(
        "INSERT INTO steering.interventions (steerer_id, session_id, verdict_id, mode_id, authority_id, uuid,
                                             expires_at, payload_text, delivery_channel, deliver_after, wake_state)
         SELECT st.id, $1, v.id, m.id, a.id, $2, now() + interval '1 hour', 'nudge', 'wake', now(), 'pending'
           FROM steering.steerers st
           CROSS JOIN steering.verdicts v CROSS JOIN steering.modes m CROSS JOIN steering.authorities a
          WHERE st.name = 'turn-guard' AND v.code = 'fired' AND m.code = 'drive' AND a.code = 'command'
         RETURNING id",
    )
    .bind(session)
    .bind(uuid::Uuid::new_v4())
    .fetch_one(handle.pool())
    .await?)
}

#[tokio::test]
async fn disable_all_pending_wakes_after_finding_none_stays_quiet_until_interventions_change()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let feed = fed(&handle);
    assert!(
        handle
            .steerer()
            .disable_all_pending_wakes()
            .await?
            .is_empty()
    );
    let wake = pending_wake(&handle).await?;
    assert!(
        handle
            .steerer()
            .disable_all_pending_wakes()
            .await?
            .is_empty(),
        "no interventions change reached the feed, so the update is not sent"
    );
    feed.record(RowChangedTable::Requests, None);
    assert!(
        handle
            .steerer()
            .disable_all_pending_wakes()
            .await?
            .is_empty()
    );
    feed.record(RowChangedTable::Interventions, None);
    assert_eq!(
        handle.steerer().disable_all_pending_wakes().await?,
        vec![wake]
    );
    let state: Option<String> =
        sqlx::query_scalar("SELECT wake_state FROM steering.interventions WHERE id = $1")
            .bind(wake)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!(state.as_deref(), Some("disabled"));
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn disable_all_pending_wakes_after_a_resync_runs_again() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let feed = fed(&handle);
    assert!(
        handle
            .steerer()
            .disable_all_pending_wakes()
            .await?
            .is_empty()
    );
    let wake = pending_wake(&handle).await?;
    feed.resync();
    assert_eq!(
        handle.steerer().disable_all_pending_wakes().await?,
        vec![wake]
    );
    db.cleanup().await?;
    Ok(())
}

async fn delivering_wake(handle: &PersistHandle, claimed_secs_ago: i64) -> anyhow::Result<i64> {
    let wake = pending_wake(handle).await?;
    sqlx::query(
        "UPDATE steering.interventions
            SET wake_state = 'delivering', wake_claimed_at = now() - $2::bigint * interval '1 second'
          WHERE id = $1",
    )
    .bind(wake)
    .bind(claimed_secs_ago)
    .execute(handle.pool())
    .await?;
    Ok(wake)
}

#[tokio::test]
async fn recover_stale_wakes_after_finding_none_stays_quiet_until_interventions_change()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let feed = fed(&handle);
    let now = chrono::Utc::now();
    assert!(
        handle
            .steerer()
            .recover_stale_wakes_at(now)
            .await?
            .is_empty()
    );
    let late = now + chrono::Duration::seconds(130);
    assert!(
        handle
            .steerer()
            .recover_stale_wakes_at(late)
            .await?
            .is_empty()
    );
    let wake = delivering_wake(&handle, 300).await?;
    let much_later = now + chrono::Duration::seconds(3600);
    assert!(
        handle
            .steerer()
            .recover_stale_wakes_at(much_later)
            .await?
            .is_empty(),
        "no interventions change reached the feed, so the update is not sent"
    );
    feed.record(RowChangedTable::Interventions, None);
    assert_eq!(
        handle.steerer().recover_stale_wakes_at(much_later).await?,
        vec![wake]
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn recover_stale_wakes_after_a_change_rechecks_once_the_claim_can_be_stale()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let _feed = fed(&handle);
    let wake = delivering_wake(&handle, 10).await?;
    let now = chrono::Utc::now();
    assert!(
        handle
            .steerer()
            .recover_stale_wakes_at(now)
            .await?
            .is_empty()
    );
    sqlx::query(
        "UPDATE steering.interventions
            SET wake_claimed_at = now() - interval '300 seconds'
          WHERE id = $1",
    )
    .bind(wake)
    .execute(handle.pool())
    .await?;
    let soon = now + chrono::Duration::seconds(60);
    assert!(
        handle
            .steerer()
            .recover_stale_wakes_at(soon)
            .await?
            .is_empty(),
        "before the recheck deadline the statement is not sent"
    );
    let after_deadline = now + chrono::Duration::seconds(130);
    assert_eq!(
        handle
            .steerer()
            .recover_stale_wakes_at(after_deadline)
            .await?,
        vec![wake]
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn claim_due_wakes_after_finding_none_stays_quiet_until_interventions_change()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let feed = fed(&handle);
    let now = chrono::Utc::now();
    assert!(
        handle
            .steerer()
            .claim_due_wakes_at(now, 10)
            .await?
            .is_empty()
    );
    let wake = pending_wake(&handle).await?;
    let much_later = now + chrono::Duration::seconds(3600);
    assert!(
        handle
            .steerer()
            .claim_due_wakes_at(much_later, 10)
            .await?
            .is_empty(),
        "no interventions change reached the feed, so the claim is not sent"
    );
    feed.record(RowChangedTable::Requests, None);
    assert!(
        handle
            .steerer()
            .claim_due_wakes_at(much_later, 10)
            .await?
            .is_empty()
    );
    feed.record(RowChangedTable::Interventions, None);
    assert_eq!(
        handle.steerer().claim_due_wakes_at(much_later, 10).await?,
        vec![wake]
    );
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn claim_due_wakes_with_a_later_pending_wake_rechecks_once_it_is_due() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let _feed = fed(&handle);
    let wake = pending_wake(&handle).await?;
    sqlx::query(
        "UPDATE steering.interventions SET deliver_after = now() + interval '600 seconds'
          WHERE id = $1",
    )
    .bind(wake)
    .execute(handle.pool())
    .await?;
    let now = chrono::Utc::now();
    assert!(
        handle
            .steerer()
            .claim_due_wakes_at(now, 10)
            .await?
            .is_empty()
    );
    sqlx::query("UPDATE steering.interventions SET deliver_after = now() WHERE id = $1")
        .bind(wake)
        .execute(handle.pool())
        .await?;
    let before_due = now + chrono::Duration::seconds(60);
    assert!(
        handle
            .steerer()
            .claim_due_wakes_at(before_due, 10)
            .await?
            .is_empty(),
        "before the earliest deliver_after the claim is not sent"
    );
    let after_due = now + chrono::Duration::seconds(700);
    assert_eq!(
        handle.steerer().claim_due_wakes_at(after_due, 10).await?,
        vec![wake]
    );
    db.cleanup().await?;
    Ok(())
}
