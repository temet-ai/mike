use std::sync::Arc;

use tokio::sync::watch::Receiver;

use super::TICK;
use crate::change_feed::{ChangeFeed, Generation};
use crate::mike_state::MikeState;
use crate::store::models::RowChangedTable;

const WATCHED: [RowChangedTable; 1] = [RowChangedTable::RequestErrors];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Noticed {
    State,
    RequestError,
}

pub(crate) struct Notices {
    states: Receiver<Arc<MikeState>>,
    states_open: bool,
    feed: ChangeFeed,
    since: Generation,
}

impl Notices {
    pub(crate) fn new(states: Receiver<Arc<MikeState>>, feed: ChangeFeed) -> Self {
        Self {
            states,
            states_open: true,
            since: feed.generation(),
            feed,
        }
    }

    pub(crate) fn state(&self) -> Arc<MikeState> {
        self.states.borrow().clone()
    }

    pub(crate) async fn next(&mut self) -> Noticed {
        loop {
            tokio::select! {
                changed = self.states.changed(), if self.states_open => match changed {
                    Ok(()) => return Noticed::State,
                    Err(_) => self.states_open = false,
                },
                now = self.feed.wait_for_change(&WATCHED, self.since, TICK) => {
                    let error = self.feed.changed_since(&WATCHED, self.since);
                    self.since = now;
                    if error {
                        return Noticed::RequestError;
                    }
                }
            }
        }
    }
}
