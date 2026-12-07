use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::scope_fixture::ScopeFixture;
use crate::change_feed::ChangeFeed;
use crate::filter::FilterKind;
use crate::filter::rule_test_support::new_drop_rule;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::refresh::FILTER_RULES;
use crate::store::persistence::proxy_repo::ProxyPersist as _;

const WAIT: Duration = Duration::from_secs(5);

async fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !done() {
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

#[tokio::test]
async fn filter_rule_written_by_other_process_reaches_running_service() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let (service, config) = fx.service().await?;
    let feed = ChangeFeed::new();
    let tracker = TaskTracker::new();
    let shutdown = CancellationToken::new();
    let before = config.load_full();
    service.spawn_rule_follower(&tracker, feed.clone(), shutdown.clone());
    assert!(
        wait_until(|| !Arc::ptr_eq(&config.load_full(), &before)).await,
        "the follower loads the rules once when it starts"
    );

    let other = PersistHandle::connect(&fx.db.database_url).await?;
    let rule = new_drop_rule(FilterKind::XmlTag, "other-process");
    other.proxy().insert_filter_rule(&rule).await?;
    let holds = || config.load().rules.iter().any(|r| r.uuid == rule.uuid);
    assert!(!holds(), "nothing reloads before the generation changes");

    feed.record(RowChangedTable::ChangeGenerations, Some(FILTER_RULES));

    assert!(
        wait_until(holds).await,
        "the rule written by another process reaches the running service"
    );
    shutdown.cancel();
    tracker.close();
    tracker.wait().await;
    drop(fx.db);
    Ok(())
}
