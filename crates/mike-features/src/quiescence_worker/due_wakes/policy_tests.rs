use super::left_alone;
use super::wake_recheck::POLICY;
use crate::actor_test_support::{ended_view, remember_view, view};
use crate::session_state::SessionKind;
use crate::session_state::actors::{self, Inputs};
use crate::store::persistence::steering::promotion::DueWakeRow;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn row(id: i64, session_id: i64) -> DueWakeRow {
    DueWakeRow {
        id,
        uuid: uuid::Uuid::new_v4(),
        session_id,
        session_uuid: uuid::Uuid::new_v4(),
        question: Some("unbacked_wait".to_owned()),
        anchor_turn_id: None,
        evaluation_id: id,
        evaluated_turn_id: id,
        mode: None,
        expires_at: chrono::Utc::now() + chrono::Duration::hours(1),
        delivered: false,
        reverted: false,
        revert_reason: None,
        payload_text: "check your mail".to_owned(),
        turn_closed: true,
        moved_on: false,
        stream_open: true,
        pushed_last_hour: 0,
    }
}

#[tokio::test]
async fn due_wake_skips_ended_session() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let (ended, live) = (950_001, 950_002);
    remember_view(ended_view(ended, SessionKind::FleetSeat));
    remember_view(view(live, SessionKind::FleetSeat));

    let screen = actors::screen(
        &persist,
        &POLICY,
        Inputs::with_cap(i64::MAX),
        &[ended, live],
    )
    .await;

    let skipped = left_alone(&row(1, ended), &screen);
    assert_eq!(
        skipped.as_ref().map(|f| (f.state, f.expire)),
        Some(("unreachable", true))
    );
    assert!(left_alone(&row(2, live), &screen).is_none());
    persist.pool().close().await;
    db.cleanup().await
}
