use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use dashmap::DashMap;
use tokio::time::Instant;

use crate::store::persistence::fleet::effort::Unlabelled;

pub const LABEL_BATCH: usize = 8;
pub const MAX_TRIES: u32 = 3;
const LABEL_EVERY: Duration = Duration::from_secs(15);
const RETRY_AFTER_OUTAGE: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Answered,
    Unanswered,
    Outage,
}

#[derive(Debug, Default)]
pub struct Queue {
    next: Option<Instant>,
    tries: HashMap<i64, u32>,
    one_at_a_time: bool,
}

static QUEUES: LazyLock<DashMap<String, Queue>> = LazyLock::new(DashMap::new);

pub fn with<T>(run: &str, change: impl FnOnce(&mut Queue) -> T) -> T {
    change(&mut QUEUES.entry(run.to_owned()).or_default())
}

pub fn forget(run: &str) {
    QUEUES.remove(run);
}

impl Queue {
    pub fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }

    pub fn rows_to_read(&self) -> i64 {
        i64::try_from(LABEL_BATCH + self.tries.len()).unwrap_or(i64::MAX)
    }

    fn tries_of(&self, step: &Unlabelled) -> u32 {
        self.tries.get(&step.request_id).copied().unwrap_or(0)
    }

    pub fn pick(&self, steps: Vec<Unlabelled>, max_tries: u32) -> Vec<Unlabelled> {
        let mut open: Vec<Unlabelled> = steps
            .into_iter()
            .filter(|step| self.tries_of(step) < max_tries)
            .collect();
        open.sort_by_key(|step| (self.tries_of(step), step.request_id));
        let untried = open.partition_point(|step| self.tries_of(step) == 0);
        let size = if self.one_at_a_time || untried == 0 {
            1
        } else {
            untried.min(LABEL_BATCH)
        };
        open.truncate(size);
        open
    }

    pub fn settle(&mut self, reply: Reply, labelled: &[i64], left: &[i64], now: Instant) {
        for step in labelled {
            self.tries.remove(step);
        }
        for step in left {
            *self.tries.entry(*step).or_default() += 1;
        }
        self.one_at_a_time = reply == Reply::Outage;
        self.next = Some(
            now + if reply == Reply::Outage {
                RETRY_AFTER_OUTAGE
            } else {
                LABEL_EVERY
            },
        );
    }

    #[cfg(test)]
    pub fn make_due(&mut self) {
        self.next = None;
    }
}

#[cfg(test)]
#[path = "effort_queue_tests.rs"]
mod tests;
