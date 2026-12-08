use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::base_state::BaseState;
use crate::machine_state::{Capability, CapabilityRow};

const REPEAT_QUIET: Duration = Duration::from_secs(60);

type Written = HashMap<Capability, (bool, Option<String>, Instant)>;

fn written() -> &'static Mutex<Written> {
    static WRITTEN: OnceLock<Mutex<Written>> = OnceLock::new();
    WRITTEN.get_or_init(Mutex::default)
}

fn worth_writing(rows: Vec<CapabilityRow>, now: Instant) -> Vec<CapabilityRow> {
    let mut written = written().lock().unwrap_or_else(PoisonError::into_inner);
    rows.into_iter()
        .filter(|row| {
            let fresh = match written.get(&row.capability) {
                Some((ok, detail, at)) => {
                    *ok != row.ok
                        || *detail != row.detail
                        || now.saturating_duration_since(*at) >= REPEAT_QUIET
                }
                None => true,
            };
            if fresh {
                written.insert(row.capability, (row.ok, row.detail.clone(), now));
            }
            fresh
        })
        .collect()
}

pub fn record_found(state: &BaseState, rows: Vec<CapabilityRow>) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let rows = worth_writing(rows, Instant::now());
    if rows.is_empty() {
        return;
    }
    state.tracker.spawn(async move {
        if let Err(error) = persist.record_capabilities(&rows).await {
            tracing::debug!(%error, "machine capabilities found on demand could not be recorded");
        }
    });
}
