use std::sync::Mutex;

use chrono::Utc;
use serde_json::json;

use super::report::{DbCostReport, ReportStatus};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::dependencies::DependencyRow;

pub const DEPENDENCY: &str = "database_load";

static LAST: Mutex<Option<&'static str>> = Mutex::new(None);

pub fn condition_of(report: &DbCostReport) -> &'static str {
    match report.status {
        ReportStatus::Degraded => "high",
        _ => "ok",
    }
}

pub fn note(persist: &PersistHandle, report: &DbCostReport) {
    let condition = condition_of(report);
    let changed = {
        let mut last = LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = *last != Some(condition);
        *last = Some(condition);
        changed
    };
    let Some(machine) = persist.host_machine() else {
        return;
    };
    if !changed {
        return;
    }
    let now = Utc::now();
    let row = DependencyRow {
        dependency: DEPENDENCY.to_owned(),
        scope: String::new(),
        condition: condition.to_owned(),
        since: now,
        detail: json!({ "db_secs_per_hour": report.db_secs_per_hour, "detail": report.detail }),
        affects_sessions: false,
        checked_at: now,
    };
    let persist = persist.clone();
    tokio::spawn(async move {
        match persist.upsert_dependency(machine, &row).await {
            Ok(()) => crate::mike_state::cache::poke(),
            Err(error) => tracing::warn!(error = %error, "database load fact not saved"),
        }
    });
}
