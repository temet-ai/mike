use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use dashmap::DashMap;

use super::bundle_memo::BundleMemo;
use super::claim_gate::ClaimGate;
use super::live_judge::LiveBundle;

#[derive(Debug, Clone, Default)]
pub struct LiveJudgeShared {
    in_flight: Arc<DashMap<i64, ()>>,
    announced_bundle: Arc<AtomicI64>,
    queue_reconciled_bundle: Arc<AtomicI64>,
    queue_reconciled_at_unix: Arc<AtomicI64>,
    claim_gate: Arc<Mutex<ClaimGate>>,
    bundles: BundleMemo<LiveBundle>,
    held_back: Arc<DashMap<i64, HeldBack>>,
    looked_for_history_at_unix: Arc<AtomicI64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HeldBack {
    until: DateTime<Utc>,
    for_good: bool,
}

pub const TRIED_AGAIN_AFTER: Duration = Duration::minutes(10);
pub const LEFT_ALONE_FOR: Duration = Duration::days(1);

pub struct InFlightGuard {
    in_flight: Arc<DashMap<i64, ()>>,
    turn_id: i64,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.in_flight.remove(&self.turn_id);
    }
}

impl LiveJudgeShared {
    pub fn try_claim(&self, turn_id: i64) -> Option<InFlightGuard> {
        if self.in_flight.insert(turn_id, ()).is_some() {
            return None;
        }
        Some(InFlightGuard {
            in_flight: self.in_flight.clone(),
            turn_id,
        })
    }

    pub fn bundles(&self) -> &BundleMemo<LiveBundle> {
        &self.bundles
    }

    pub fn is_in_flight(&self, turn_id: i64) -> bool {
        self.in_flight.contains_key(&turn_id)
    }

    pub fn first_sight_of_bundle(&self, bundle_id: i64) -> bool {
        self.announced_bundle.swap(bundle_id, Ordering::AcqRel) != bundle_id
    }

    pub fn queue_reconcile_due(&self, bundle_id: i64, now_unix: i64, max_age_secs: i64) -> bool {
        self.queue_reconciled_bundle.load(Ordering::Acquire) != bundle_id
            || now_unix - self.queue_reconciled_at_unix.load(Ordering::Acquire) >= max_age_secs
    }

    pub fn claim_due(
        &self,
        bundle_id: i64,
        unchanged: bool,
        settle: Duration,
        now: DateTime<Utc>,
    ) -> bool {
        self.claim_gate.lock().map_or(true, |mut gate| {
            gate.should_claim(bundle_id, unchanged, settle, now)
        })
    }

    pub fn claimed(&self, bundle_id: i64, found: usize, fed: bool, now: DateTime<Utc>) {
        if let Ok(mut gate) = self.claim_gate.lock() {
            gate.settle(bundle_id, found, fed, now);
        }
    }

    pub fn try_later(&self, turn_id: i64, now: DateTime<Utc>) {
        let held = HeldBack {
            until: now + TRIED_AGAIN_AFTER,
            for_good: false,
        };
        self.held_back.insert(turn_id, held);
    }

    pub fn leave_alone(&self, turn_id: i64, now: DateTime<Utc>) {
        let held = HeldBack {
            until: now + LEFT_ALONE_FOR,
            for_good: true,
        };
        self.held_back.insert(turn_id, held);
    }

    pub fn held_back(&self, now: DateTime<Utc>) -> Vec<i64> {
        self.held_back.retain(|_, held| held.until > now);
        self.held_back.iter().map(|held| *held.key()).collect()
    }

    pub fn left_alone(&self) -> i64 {
        let count = self.held_back.iter().filter(|held| held.for_good).count();
        i64::try_from(count).unwrap_or(i64::MAX)
    }

    pub fn may_look_for_history(&self, now_unix: i64, every_secs: i64) -> bool {
        self.looked_for_history_at_unix
            .try_update(Ordering::AcqRel, Ordering::Acquire, |last| {
                (now_unix - last >= every_secs).then_some(now_unix)
            })
            .is_ok()
    }

    pub fn note_queue_reconciled(&self, bundle_id: i64, now_unix: i64) {
        self.queue_reconciled_bundle
            .store(bundle_id, Ordering::Release);
        self.queue_reconciled_at_unix
            .store(now_unix, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::{LEFT_ALONE_FOR, LiveJudgeShared, TRIED_AGAIN_AFTER};

    #[test]
    fn in_flight_guard_removes_on_drop() {
        let shared = LiveJudgeShared::default();
        let guard = shared.try_claim(7);
        assert!(guard.is_some());
        assert!(shared.is_in_flight(7));
        assert!(
            shared.try_claim(7).is_none(),
            "a second path must not judge the same turn"
        );
        drop(guard);
        assert!(!shared.is_in_flight(7));
        assert!(shared.try_claim(7).is_some());
    }

    #[test]
    fn queue_reconcile_is_due_at_boot_on_a_bundle_change_and_after_max_age() {
        let shared = LiveJudgeShared::default();
        assert!(shared.queue_reconcile_due(4, 1_000, 3_600));
        shared.note_queue_reconciled(4, 1_000);
        assert!(!shared.queue_reconcile_due(4, 1_100, 3_600));
        assert!(shared.queue_reconcile_due(5, 1_100, 3_600));
        assert!(shared.queue_reconcile_due(4, 4_600, 3_600));
    }

    #[test]
    fn a_turn_held_back_returns_and_one_left_alone_counts_as_done_for_the_day() {
        let shared = LiveJudgeShared::default();
        let now = Utc::now();
        shared.try_later(1, now);
        shared.leave_alone(2, now);
        let mut held = shared.held_back(now);
        held.sort_unstable();
        assert_eq!((held, shared.left_alone()), (vec![1, 2], 1));
        assert_eq!(shared.held_back(now + TRIED_AGAIN_AFTER), vec![2]);
        assert!(shared.held_back(now + LEFT_ALONE_FOR).is_empty());
        assert_eq!(shared.left_alone(), 0);
    }

    #[test]
    fn history_is_looked_for_once_an_hour() {
        let shared = LiveJudgeShared::default();
        assert!(shared.may_look_for_history(10_000, 3_600));
        assert!(!shared.may_look_for_history(13_599, 3_600));
        assert!(shared.may_look_for_history(13_600, 3_600));
    }

    #[test]
    fn a_bundle_is_announced_once() {
        let shared = LiveJudgeShared::default();
        assert!(shared.first_sight_of_bundle(4));
        assert!(!shared.first_sight_of_bundle(4));
        assert!(shared.first_sight_of_bundle(5));
    }
}
