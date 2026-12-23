use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::store::models::{InterceptedRequest, RequestId};

#[derive(Debug, Clone)]
struct Deferred {
    session_id: String,
    request_at: DateTime<Utc>,
    reason: String,
    kept_by_retry: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct UnrecordedCapture {
    pub session_id: String,
    pub request_at: DateTime<Utc>,
    pub given_up_at: DateTime<Utc>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct WaitingCapture {
    pub session_id: String,
    pub request_at: DateTime<Utc>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CaptureRetryHealth {
    pub waiting_count: usize,
    pub recorded_late_count: u64,
    pub unrecorded_count: usize,
    pub waiting: Vec<WaitingCapture>,
    pub unrecorded: Vec<UnrecordedCapture>,
}

#[derive(Default)]
struct Ledger {
    waiting: HashMap<u64, Deferred>,
    recorded_late: u64,
    unrecorded: Vec<UnrecordedCapture>,
}

static LEDGER: OnceLock<Mutex<Ledger>> = OnceLock::new();

fn with_ledger<T>(f: impl FnOnce(&mut Ledger) -> T) -> T {
    let ledger = LEDGER.get_or_init(Mutex::default);
    let mut guard = ledger.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

pub fn defer(id: RequestId, req: &InterceptedRequest, reason: &str) {
    let entry = Deferred {
        session_id: req.session_id.clone(),
        request_at: req.created_at,
        reason: reason.to_string(),
        kept_by_retry: false,
    };
    with_ledger(|l| l.waiting.insert(id.as_u64(), entry));
}

pub fn note_kept_by_retry(id: RequestId) {
    with_ledger(|l| {
        if let Some(deferred) = l.waiting.get_mut(&id.as_u64()) {
            deferred.kept_by_retry = true;
        }
    });
}

pub fn is_kept_by_retry(id: RequestId) -> bool {
    with_ledger(|l| l.waiting.get(&id.as_u64()).is_some_and(|d| d.kept_by_retry))
}

pub fn is_deferred(id: RequestId) -> bool {
    with_ledger(|l| l.waiting.contains_key(&id.as_u64()))
}

pub fn note_recorded_late(id: RequestId) {
    with_ledger(|l| {
        if l.waiting.remove(&id.as_u64()).is_some() {
            l.recorded_late = l.recorded_late.saturating_add(1);
        }
    });
}

pub fn note_gave_up(id: RequestId, reason: &str) {
    let removed = with_ledger(|l| l.waiting.remove(&id.as_u64()));
    if let Some(deferred) = removed {
        note_unrecorded(&deferred.session_id, deferred.request_at, reason);
    }
}

pub fn note_unrecorded(session_id: &str, request_at: DateTime<Utc>, reason: &str) {
    let entry = UnrecordedCapture {
        session_id: session_id.to_string(),
        request_at,
        given_up_at: Utc::now(),
        reason: reason.to_string(),
    };
    tracing::error!(
        session_id = %session_id,
        request_at = %request_at,
        reason,
        "request could not be recorded; counted in /api/health unrecorded_captures"
    );
    with_ledger(|l| l.unrecorded.push(entry));
}

pub fn health() -> CaptureRetryHealth {
    with_ledger(|l| {
        let mut waiting: Vec<WaitingCapture> = l
            .waiting
            .values()
            .map(|d| WaitingCapture {
                session_id: d.session_id.clone(),
                request_at: d.request_at,
                reason: d.reason.clone(),
            })
            .collect();
        waiting.sort_by(|a, b| (a.request_at, &a.session_id).cmp(&(b.request_at, &b.session_id)));
        CaptureRetryHealth {
            waiting_count: waiting.len(),
            recorded_late_count: l.recorded_late,
            unrecorded_count: l.unrecorded.len(),
            waiting,
            unrecorded: l.unrecorded.clone(),
        }
    })
}
