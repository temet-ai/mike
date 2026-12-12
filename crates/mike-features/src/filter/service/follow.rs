use std::sync::Arc;

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::FilterService;
use crate::change_feed::ChangeFeed;
use crate::store::persistence::project_state::refresh::{
    follow_generation, generation_subscription,
};

impl FilterService {
    pub fn spawn_rule_follower(
        self: &Arc<Self>,
        feed: ChangeFeed,
        shutdown: CancellationToken,
    ) -> JoinHandle<()> {
        let service = Arc::clone(self);
        let dirty = generation_subscription(&feed);
        let persist = self.persist.clone();
        tokio::spawn(async move {
            follow_generation(
                persist,
                feed,
                dirty,
                service.initial_checkpoint,
                shutdown,
                || {
                    let service = Arc::clone(&service);
                    async move { service.reload_from_db().await }
                },
            )
            .await;
        })
    }
}
