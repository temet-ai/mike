use std::time::Duration;

use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use super::super::*;
use crate::change_feed::ChangeFeed;
use crate::mike_state::{feed, listener};

fn outlets_parts() -> (broadcast::Sender<ProxyEvent>, ConfigReloader) {
    let (tx, _rx) = broadcast::channel(8);
    (tx, ConfigReloader::default())
}

fn current_state() -> Option<listener::ListenerState> {
    listener::current().map(|fact| fact.state)
}

#[tokio::test]
async fn listener_state_follows_connect_backoff_and_notice() {
    listener::set(listener::ListenerState::Connecting);
    assert_eq!(current_state(), Some(listener::ListenerState::Connecting));

    let (event_tx, reloader) = outlets_parts();
    let outlets = Outlets {
        event_tx: &event_tx,
        reloader: &reloader,
    };
    let quiet = CancellationToken::new();
    let (mut backoff, mut in_backoff) = (BACKOFF_INITIAL, false);
    handle_try_recv(Ok(None), outlets, &mut backoff, &mut in_backoff, &quiet).await;
    assert_eq!(current_state(), Some(listener::ListenerState::Connected));
    let since = listener::current().map(|fact| fact.since);

    listener::noticed();
    let first_notice = listener::current().and_then(|fact| fact.last_notice_at);
    assert!(first_notice.is_some());
    listener::noticed();
    assert_eq!(
        listener::current().and_then(|fact| fact.last_notice_at),
        first_notice,
        "a second notice within a minute is not recorded again"
    );
    assert_eq!(listener::current().map(|fact| fact.since), since);

    let failed = sqlx::Error::PoolTimedOut;
    handle_try_recv(Err(failed), outlets, &mut backoff, &mut in_backoff, &quiet).await;
    assert_eq!(current_state(), Some(listener::ListenerState::BackingOff));
    handle_try_recv(Ok(None), outlets, &mut backoff, &mut in_backoff, &quiet).await;
    assert_eq!(current_state(), Some(listener::ListenerState::Connected));
}

#[tokio::test]
async fn feed_is_not_fed_while_listener_backs_off() {
    let feed = ChangeFeed::default();
    let (tx, rx) = broadcast::channel(4);
    crate::change_feed::spawn_change_feed(
        &feed,
        None,
        rx,
        CancellationToken::new(),
        &tokio_util::task::TaskTracker::new(),
    );
    listener::set(listener::ListenerState::Connected);
    assert!(feed.is_fed());

    listener::set(listener::ListenerState::BackingOff);
    assert!(!feed.is_fed(), "a feed that hears nothing is not trusted");
    assert!(
        feed::is_alive(),
        "the pump keeps running while the listener backs off"
    );

    listener::set(listener::ListenerState::Connected);
    assert!(feed.is_fed());
    drop(tx);
    tokio::time::timeout(Duration::from_secs(2), async {
        while feed::is_alive() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .ok();
    assert!(!feed.is_fed(), "a stopped pump is not fed");
}
