use mike_base::bounded_map::BoundedMap;

use super::splice::InjectedBlocks;
use crate::store::models::RequestId;

const LANES: usize = 1024;
const ANSWERED_REQUESTS: usize = 4096;

#[derive(Debug, Clone)]
pub struct Attempt {
    pub words: u64,
    pub block: InjectedBlocks,
    request: Option<RequestId>,
}

pub struct Attempts {
    latest: BoundedMap<String, Attempt>,
    answered: BoundedMap<RequestId, ()>,
}

impl Default for Attempts {
    fn default() -> Self {
        Self {
            latest: BoundedMap::new(LANES),
            answered: BoundedMap::new(ANSWERED_REQUESTS),
        }
    }
}

impl Attempts {
    pub fn begin(&self, lane: &str, words: u64, block: InjectedBlocks) {
        let attempt = Attempt {
            words,
            block,
            request: None,
        };
        self.latest.insert(lane.to_owned(), attempt);
    }

    pub fn sent_by(&self, lane: &str, request: RequestId) {
        let lane = lane.to_owned();
        if let Some(attempt) = self.latest.get(&lane) {
            let request = Some(request);
            self.latest.insert(lane, Attempt { request, ..attempt });
        }
    }

    pub fn answered(&self, request: RequestId) {
        self.answered.insert(request, ());
    }

    pub fn take_unanswered(&self, lane: &str) -> Option<Attempt> {
        self.latest.remove(&lane.to_owned()).filter(|attempt| {
            attempt
                .request
                .is_none_or(|request| !self.answered.contains(&request))
        })
    }
}
