use std::collections::BTreeSet;
use std::sync::Arc;

use tokio::sync::watch;
use uuid::Uuid;

#[derive(Default)]
struct Open {
    next: u64,
    turns: BTreeSet<(Uuid, u64)>,
}

impl Open {
    fn has_earlier(&self, to: Uuid, number: u64) -> bool {
        self.turns.range((to, 0)..(to, number)).next().is_some()
    }
}

pub(crate) struct Lanes(watch::Sender<Open>);

impl Default for Lanes {
    fn default() -> Self {
        Self(watch::Sender::new(Open::default()))
    }
}

impl Lanes {
    pub(crate) fn enter(self: &Arc<Self>, to: Uuid) -> Turn {
        let mut number = 0;
        self.0.send_modify(|open| {
            number = open.next;
            open.next += 1;
            open.turns.insert((to, number));
        });
        Turn {
            lanes: self.clone(),
            to,
            number,
        }
    }
}

pub(crate) struct Turn {
    lanes: Arc<Lanes>,
    to: Uuid,
    number: u64,
}

impl Turn {
    pub(super) fn is_behind(&self) -> bool {
        self.lanes.0.borrow().has_earlier(self.to, self.number)
    }

    pub(super) async fn arrives(&self) {
        let mut open = self.lanes.0.subscribe();
        let _ = open
            .wait_for(|open| !open.has_earlier(self.to, self.number))
            .await;
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.lanes.0.send_modify(|open| {
            open.turns.remove(&(self.to, self.number));
        });
    }
}

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod tests;
