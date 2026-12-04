pub mod admission;
pub mod policy;

#[cfg(test)]
pub mod gate_tests;

use std::time::{Duration, Instant};

use dashmap::DashMap;

use crate::store::RequestStore;
use crate::store::models::{ReminderSource, SELF_IDENTITY_ID_LINE, SystemReminder};

pub use admission::{ALREADY_HELD, ALREADY_IN_REQUEST, Admission};
pub use policy::{InjectionPolicy, RepeatRule, policy_for};

const SWEEP_THRESHOLD: usize = 1000;

const STALE_AFTER: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct InjectionGate {
    woke: DashMap<String, Instant>,
}

impl InjectionGate {
    pub fn admit(&self, session_id: &str, reminder: &SystemReminder) -> Admission {
        self.admit_for_request(session_id, reminder, &[])
    }

    pub fn admit_for_request(
        &self,
        session_id: &str,
        reminder: &SystemReminder,
        body_bytes: &[u8],
    ) -> Admission {
        let policy = policy_for(&reminder.source);
        match policy.repeat {
            RepeatRule::OncePerSessionPerContent => {
                if held(session_id, reminder) {
                    return Admission::Suppressed(ALREADY_HELD);
                }
            }
            RepeatRule::WhenAbsentFromRequest => {
                if marker_present_in_request(reminder, body_bytes) {
                    return Admission::Suppressed(ALREADY_IN_REQUEST);
                }
                if held(session_id, reminder) {
                    return Admission::Suppressed(ALREADY_HELD);
                }
            }
            RepeatRule::Always => {}
        }
        if !policy.may_wake {
            return Admission::DeliverAppendOnly;
        }
        match policy.min_wake_interval {
            Some(window) if self.woke_within(session_id, &policy, window) => {
                Admission::DeliverWakeThrottled
            }
            _ => Admission::DeliverAndWake,
        }
    }

    pub fn record_delivery(&self, session_id: &str, reminder: &SystemReminder) {
        crate::held_blocks::note_sent(session_id, &reminder.payload);
    }

    pub fn record_wake(&self, session_id: &str, reminder: &SystemReminder) {
        let policy = policy_for(&reminder.source);
        if policy.min_wake_interval.is_none() {
            return;
        }
        sweep_stale(&self.woke);
        self.woke
            .insert(wake_key(session_id, &policy), Instant::now());
    }

    fn woke_within(&self, session_id: &str, policy: &InjectionPolicy, window: Duration) -> bool {
        self.woke
            .get(&wake_key(session_id, policy))
            .is_some_and(|last| last.elapsed() < window)
    }

    #[cfg(test)]
    fn backdate_wake(&self, session_id: &str, reminder: &SystemReminder, age: Duration) {
        let policy = policy_for(&reminder.source);
        self.woke.insert(
            wake_key(session_id, &policy),
            Instant::now() - age - Duration::from_secs(1),
        );
    }
}

pub fn enqueue_if_admitted(
    gate: &InjectionGate,
    store: &mut RequestStore,
    session_id: &str,
    reminder: SystemReminder,
) -> bool {
    if let Some(reason) = gate.admit(session_id, &reminder).suppression_reason() {
        tracing::debug!(
            session_id,
            reason,
            source = ?reminder.source,
            "injection gate refused a reminder before it reached the queue"
        );
        return false;
    }
    store.enqueue_reminder(session_id, reminder);
    true
}

fn marker_present_in_request(reminder: &SystemReminder, body_bytes: &[u8]) -> bool {
    if !matches!(reminder.source, ReminderSource::SelfIdentity) {
        return false;
    }
    let Some(id_line) = reminder
        .payload
        .lines()
        .find(|line| line.starts_with(SELF_IDENTITY_ID_LINE))
    else {
        return false;
    };
    std::str::from_utf8(body_bytes).is_ok_and(|body| body.contains(id_line))
}

fn held(session_id: &str, reminder: &SystemReminder) -> bool {
    crate::held_blocks::holds_text(session_id, &reminder.payload) == Some(true)
}

fn wake_key(session_id: &str, policy: &InjectionPolicy) -> String {
    format!("{session_id}\u{1f}{}", policy.source_kind)
}

fn sweep_stale(map: &DashMap<String, Instant>) {
    if map.len() <= SWEEP_THRESHOLD {
        return;
    }
    map.retain(|_, last| last.elapsed() < STALE_AFTER);
}
