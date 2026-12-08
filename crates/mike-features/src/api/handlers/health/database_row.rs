use chrono::Utc;
use serde_json::json;

use super::capture_outage::CaptureOutageEvent;
use crate::state::AppState;
use crate::store::persistence::ActiveDbTarget;
use crate::store::persistence::state::dependencies::DependencyRow;

pub const DEPENDENCY: &str = "database";

fn tier(state: &AppState) -> &'static str {
    match state
        .persist()
        .map(crate::store::persistence::PersistHandle::active_target)
    {
        Some(ActiveDbTarget::LocalFallback) => "local_fallback",
        _ => "shared",
    }
}

pub fn row_of(event: &CaptureOutageEvent, tier: &str) -> DependencyRow {
    let now = Utc::now();
    match event {
        CaptureOutageEvent::Down { since, reason } => DependencyRow {
            dependency: DEPENDENCY.to_owned(),
            scope: String::new(),
            condition: "down".to_owned(),
            since: *since,
            detail: json!({ "tier": tier, "reason": reason }),
            affects_sessions: true,
            checked_at: now,
        },
        CaptureOutageEvent::Recovered { since } => DependencyRow {
            dependency: DEPENDENCY.to_owned(),
            scope: String::new(),
            condition: "answering".to_owned(),
            since: now,
            detail: json!({ "tier": tier, "last_down_since": since, "last_down_until": now }),
            affects_sessions: true,
            checked_at: now,
        },
    }
}

pub fn write(state: &AppState, event: &CaptureOutageEvent) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let Some(machine) = persist.host_machine() else {
        return;
    };
    let row = row_of(event, tier(state));
    tokio::spawn(async move {
        match persist.upsert_dependency(machine, &row).await {
            Ok(()) => crate::mike_state::cache::poke(),
            Err(error) => tracing::warn!(
                error = %error,
                condition = row.condition,
                "database dependency fact not saved; the recovery row records the down period"
            ),
        }
    });
}
