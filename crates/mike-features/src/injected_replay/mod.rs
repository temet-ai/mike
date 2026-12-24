pub mod attempts;
mod place;
mod plan;
pub mod splice;
pub mod store;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;

use bytes::Bytes;
use dashmap::DashMap;

use crate::bounded_map::BoundedMap;
use crate::conversation::ContinuedReply;
use crate::extract::signals::RequestSignals;
use crate::pipeline::StageBody;
use crate::wire::manifest::AppliedStage;
use attempts::{Attempt, AwaitedAnswer};
use splice::InjectedBlocks;

pub const STAGE: &str = "injected_block_replay";
const DEFAULT_LANE_CAPACITY: usize = 256;
const RECORDS_PER_MESSAGE: usize = 4;
const MAX_RECORDS_PER_LANE: usize = 1024 * RECORDS_PER_MESSAGE;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordKey {
    pub lane: String,
    pub identities: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct TakenOut {
    pub left: Vec<InjectedBlocks>,
    before: Vec<InjectedBlocks>,
    attempt: Option<Attempt>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReplayReport {
    pub replayed_indices: Vec<usize>,
    pub held: usize,
    pub changes: RecordChanges,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RecordChanges {
    pub recorded: Vec<InjectedBlocks>,
    pub sent_bare: Vec<u64>,
}

#[derive(Debug, Default)]
struct LaneRecords {
    by_identity: HashMap<u64, InjectedBlocks>,
    order: VecDeque<u64>,
}

impl LaneRecords {
    fn remove(&mut self, identity: u64) {
        if self.by_identity.remove(&identity).is_some() {
            self.order.retain(|i| *i != identity);
        }
    }

    fn insert(&mut self, record: InjectedBlocks) {
        let identity = record.identity;
        if self.by_identity.insert(identity, record).is_none() {
            self.order.push_back(identity);
        }
        while self.order.len() > MAX_RECORDS_PER_LANE {
            if let Some(oldest) = self.order.pop_front() {
                self.by_identity.remove(&oldest);
            }
        }
    }
}

pub struct InjectedBlockRegistry {
    lanes: DashMap<String, LaneRecords>,
    attempts: BoundedMap<String, Attempt>,
    order: Mutex<VecDeque<String>>,
    in_use: Mutex<HashSet<String>>,
    capacity: usize,
}

impl Default for InjectedBlockRegistry {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_LANE_CAPACITY)
    }
}

impl InjectedBlockRegistry {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            lanes: DashMap::new(),
            attempts: BoundedMap::new(capacity),
            order: Mutex::new(VecDeque::new()),
            in_use: Mutex::new(HashSet::new()),
            capacity: capacity.max(1),
        }
    }

    pub fn replay(&self, lane: &str, body: &[u8]) -> Option<(Bytes, ReplayReport)> {
        let unanswered = self
            .attempts
            .remove(&lane.to_owned())
            .filter(|attempt| attempt.answer.is_outstanding());
        let entry = self.lanes.get(lane)?;
        let spliced = splice::splice_all(body, &entry.by_identity, unanswered.as_ref())?;
        let held = entry.by_identity.len();
        drop(entry);
        let changes = RecordChanges {
            recorded: spliced.settled,
            sent_bare: spliced.sent_bare,
        };
        self.apply(lane, &changes);
        if let Some(attempt) = unanswered.filter(|_| spliced.tried_again) {
            self.attempts.insert(lane.to_owned(), attempt);
        }
        if spliced.continuation || !spliced.message_indices.is_empty() {
            lock(&self.in_use).insert(lane.to_owned());
        }
        let report = ReplayReport {
            held,
            replayed_indices: spliced.message_indices,
            changes,
        };
        Some((Bytes::from(spliced.body), report))
    }

    fn apply(&self, lane: &str, changes: &RecordChanges) {
        if changes == &RecordChanges::default() {
            return;
        }
        if let Some(mut records) = self.lanes.get_mut(lane) {
            for identity in &changes.sent_bare {
                records.remove(*identity);
            }
            for record in &changes.recorded {
                records.insert(record.clone());
            }
        }
    }

    pub fn take_lanes_in_use(&self) -> Vec<String> {
        lock(&self.in_use).drain().collect()
    }

    pub fn mark_in_use(&self, lanes: Vec<String>) {
        lock(&self.in_use).extend(lanes);
    }

    pub fn forget(&self, expired: &[(String, u64)]) {
        let mut emptied = Vec::new();
        for (lane, identity) in expired {
            let Some(mut records) = self.lanes.get_mut(lane) else {
                continue;
            };
            records.remove(*identity);
            if records.by_identity.is_empty() {
                emptied.push(lane.clone());
            }
        }
        for lane in emptied {
            self.lanes.remove_if(&lane, |_, r| r.by_identity.is_empty());
            if !self.lanes.contains_key(&lane) {
                lock(&self.order).retain(|l| l != &lane);
            }
        }
    }

    pub fn capture(
        &self,
        lane: &str,
        original: &[u8],
        injected: &[u8],
        reply: &ContinuedReply,
    ) -> Vec<InjectedBlocks> {
        let Some(captured) = splice::capture(original, injected, reply) else {
            return Vec::new();
        };
        for record in &captured.blocks {
            self.restore(lane, record.clone());
        }
        if let Some(attempt) = captured.attempt {
            self.attempts.insert(lane.to_owned(), attempt);
        }
        captured.blocks
    }

    pub fn awaited_answer(&self, lane: &str) -> Option<AwaitedAnswer> {
        self.attempts
            .get(&lane.to_owned())
            .map(|attempt| attempt.answer)
    }

    pub fn take_out(&self, key: &RecordKey, texts: &[&str]) -> Option<TakenOut> {
        let mut records = self.lanes.get_mut(&key.lane)?;
        let before: Vec<InjectedBlocks> = key
            .identities
            .iter()
            .filter_map(|identity| records.by_identity.get(identity).cloned())
            .collect();
        let left: Vec<InjectedBlocks> = before
            .iter()
            .filter_map(|record| record.without(texts))
            .collect();
        for record in &before {
            records.remove(record.identity);
        }
        for record in &left {
            records.insert(record.clone());
        }
        drop(records);
        let attempt = self.take_out_of_the_attempt(key, texts);
        (!before.is_empty() || attempt.is_some()).then_some(TakenOut {
            left,
            before,
            attempt,
        })
    }

    fn take_out_of_the_attempt(&self, key: &RecordKey, texts: &[&str]) -> Option<Attempt> {
        let attempt = self
            .attempts
            .get(&key.lane)
            .filter(|attempt| attempt.is_recorded_under(&key.identities))?;
        match attempt.block.without(texts) {
            Some(block) => self.attempts.insert(
                key.lane.clone(),
                Attempt {
                    block,
                    ..attempt.clone()
                },
            ),
            None => drop(self.attempts.remove(&key.lane)),
        }
        Some(attempt)
    }

    pub fn put_back(&self, key: &RecordKey, taken_out: TakenOut) {
        for record in taken_out.before {
            self.restore(&key.lane, record);
        }
        let superseded = self
            .attempts
            .get(&key.lane)
            .is_some_and(|now| !now.is_recorded_under(&key.identities));
        if let Some(attempt) = taken_out.attempt.filter(|_| !superseded) {
            self.attempts.insert(key.lane.clone(), attempt);
        }
    }

    pub fn restore(&self, lane: &str, record: InjectedBlocks) {
        let is_new = !self.lanes.contains_key(lane);
        self.lanes
            .entry(lane.to_string())
            .or_default()
            .insert(record);
        if is_new {
            self.track_lane(lane);
        }
    }

    fn track_lane(&self, lane: &str) {
        let mut order = lock(&self.order);
        order.retain(|l| l != lane);
        order.push_back(lane.to_string());
        while order.len() > self.capacity {
            if let Some(oldest) = order.pop_front() {
                self.lanes.remove(&oldest);
            }
        }
    }

    #[cfg(test)]
    pub fn records_in(&self, lane: &str) -> usize {
        self.lanes.get(lane).map_or(0, |r| r.by_identity.len())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn lane_key(signals: &RequestSignals) -> String {
    let lane = match (&signals.claude_code_agent_id, &signals.turn_origin) {
        (Some(agent), _) => format!("agent:{agent}"),
        (
            None,
            crate::extract::request::TurnOrigin::Primary
            | crate::extract::request::TurnOrigin::PrimaryFirst,
        ) => "primary".to_string(),
        (None, origin) => origin.to_string(),
    };
    format!("{}:{lane}", signals.session_id)
}

#[derive(Default)]
pub struct RequestReplay {
    pub changes: RecordChanges,
    pub awaited_answer: Option<AwaitedAnswer>,
}

impl RequestReplay {
    pub fn capture(
        &mut self,
        registry: &InjectedBlockRegistry,
        lane: &str,
        (original, sent): (&[u8], &[u8]),
        reply: &ContinuedReply,
    ) -> Option<RecordKey> {
        let captured = registry.capture(lane, original, sent, reply);
        let identities: Vec<u64> = captured.iter().map(|record| record.identity).collect();
        self.changes.recorded.extend(captured);
        self.awaited_answer = registry.awaited_answer(lane);
        (!identities.is_empty()).then(|| RecordKey {
            lane: lane.to_owned(),
            identities,
        })
    }
}

pub fn replay_into(
    registry: &InjectedBlockRegistry,
    lane: &str,
    body: &mut StageBody,
) -> RequestReplay {
    let changes = splice_into(registry, lane, body);
    RequestReplay {
        changes,
        awaited_answer: registry.awaited_answer(lane),
    }
}

fn splice_into(
    registry: &InjectedBlockRegistry,
    lane: &str,
    body: &mut StageBody,
) -> RecordChanges {
    let Some((new_body, report)) = registry.replay(lane, body.body()) else {
        return RecordChanges::default();
    };
    if report.replayed_indices.is_empty() {
        return report.changes;
    }
    let parameters = serde_json::json!({
        "message_indices": report.replayed_indices,
        "held": report.held,
    });
    body.rewrite(
        new_body.clone(),
        AppliedStage {
            stage: STAGE,
            policy_id: STAGE,
            policy_version: 1,
            resolved_parameters: parameters,
            new_bytes: new_body.as_ref(),
            targets: Vec::new(),
            reason_code: "injected_block_replayed",
            detail: Some(format!(
                "replayed into messages {:?}",
                report.replayed_indices
            )),
        },
    );
    report.changes
}
