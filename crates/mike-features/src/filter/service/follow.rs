use std::sync::Arc;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::FilterService;
use crate::change_feed::ChangeFeed;
use crate::store::persistence::project_state::refresh::{
    FILTER_RULES, follow_generation, generation_subscription,
};

impl FilterService {
    pub fn spawn_rule_follower(
        self: &Arc<Self>,
        tracker: &TaskTracker,
        feed: ChangeFeed,
        shutdown: CancellationToken,
    ) {
        let service = Arc::clone(self);
        let dirty = generation_subscription(&feed);
        tracker.spawn(async move {
            follow_generation(feed, dirty, FILTER_RULES, shutdown, || {
                let service = Arc::clone(&service);
                async move {
                    if let Err(error) = service.reload_from_db().await {
                        tracing::warn!(%error, "filter rules: reload after a change in the database failed");
                    }
                }
            })
            .await;
        });
    }
}
