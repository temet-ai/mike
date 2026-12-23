pub mod admission;
pub mod policy;

#[cfg(test)]
mod append_tests;
#[cfg(test)]
mod delivery_point_tests;
#[cfg(test)]
pub mod gate_tests;

use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::reminders::appender::AppendRefusal;
use crate::state_store::{MemoKind, MemoView, Read};
use crate::store::RequestStore;
use crate::store::models::{ReminderSource, RequestId, SELF_IDENTITY_ID_LINE, SystemReminder};

pub use admission::{ALREADY_HELD, ALREADY_IN_REQUEST, Admission};
pub use policy::{InjectionPolicy, RepeatRule, policy_for};

const STALE_AFTER: Duration = Duration::from_secs(5 * 60);

static WOKE: MemoView<DateTime<Utc>> = MemoView::new(MemoKind::Wake);

#[derive(Default)]
pub struct InjectionGate;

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
        if let Some(reason) = suppression(session_id, reminder, body_bytes) {
            return Admission::Suppressed(reason);
        }
        let policy = policy_for(&reminder.source);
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
        remember_wake(session_id, &policy, Utc::now());
    }

    fn woke_within(&self, session_id: &str, policy: &InjectionPolicy, window: Duration) -> bool {
        match WOKE.get(session_id, policy.source_kind) {
            Read::Unknown => true,
            Read::Known(last) => last.is_some_and(|at| {
                Utc::now()
                    .signed_duration_since(*at)
                    .to_std()
                    .is_ok_and(|age| age < window)
            }),
        }
    }

    #[cfg(test)]
    fn backdate_wake(&self, session_id: &str, reminder: &SystemReminder, age: Duration) {
        let policy = policy_for(&reminder.source);
        let at = Utc::now() - age - Duration::from_secs(1);
        remember_wake(session_id, &policy, at);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Suppressed(&'static str),
    NoUserTurn,
    Unspliceable,
}

pub fn suppression(
    session_id: &str,
    reminder: &SystemReminder,
    body_bytes: &[u8],
) -> Option<&'static str> {
    match policy_for(&reminder.source).repeat {
        RepeatRule::OncePerSessionPerContent => held(session_id, reminder).then_some(ALREADY_HELD),
        RepeatRule::WhenAbsentFromRequest => {
            if marker_present_in_request(reminder, body_bytes) {
                Some(ALREADY_IN_REQUEST)
            } else {
                held(session_id, reminder).then_some(ALREADY_HELD)
            }
        }
        RepeatRule::Always => None,
    }
}

pub fn append(
    session_id: &str,
    reminder: &SystemReminder,
    body_bytes: &[u8],
    request_id: RequestId,
) -> Result<Vec<u8>, Refusal> {
    if let Some(reason) = suppression(session_id, reminder, body_bytes) {
        return Err(Refusal::Suppressed(reason));
    }
    let appended = crate::reminders::appender::append_block_to_last_user_message(
        body_bytes,
        &reminder.payload,
    )
    .map_err(|refusal| match refusal {
        AppendRefusal::NoUserTurn => Refusal::NoUserTurn,
        AppendRefusal::Unspliceable => {
            tracing::debug!(
                %request_id,
                source = ?reminder.source,
                "the last user message's span could not be found; request left unchanged"
            );
            Refusal::Unspliceable
        }
    })?;
    crate::held_blocks::note_sent(session_id, &reminder.payload);
    Ok(appended)
}

pub fn not_received(session_id: &str, reminder: &SystemReminder) {
    if policy_for(&reminder.source).repeat == RepeatRule::OncePerSessionPerContent {
        crate::held_blocks::release(session_id, &reminder.payload);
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

fn remember_wake(session_id: &str, policy: &InjectionPolicy, at: DateTime<Utc>) {
    WOKE.put(session_id, policy.source_kind, at, Some(at + STALE_AFTER));
}
