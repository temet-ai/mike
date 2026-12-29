use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use super::report::DbCostReport;
use crate::store::persistence::state::dependencies::DependencyRow;
use crate::store::persistence::{PersistError, PersistHandle};

pub const DEPENDENCY: &str = "database_load";

pub fn condition_of(report: &DbCostReport) -> &'static str {
    if report.total_over_alarm {
        "high"
    } else {
        "ok"
    }
}

pub async fn write(
    persist: &PersistHandle,
    machine: Uuid,
    report: &DbCostReport,
) -> Result<bool, PersistError> {
    if report.window_secs.is_none() {
        return Ok(false);
    }
    let now = Utc::now();
    let row = DependencyRow {
        dependency: DEPENDENCY.to_owned(),
        scope: String::new(),
        condition: condition_of(report).to_owned(),
        since: now,
        detail: json!({ "db_secs_per_hour": report.db_secs_per_hour, "detail": report.detail }),
        affects_sessions: false,
        checked_at: now,
    };
    persist.upsert_dependency(machine, &row).await?;
    Ok(true)
}

pub fn note(persist: &PersistHandle, report: &DbCostReport) {
    let Some(machine) = persist.host_machine() else {
        return;
    };
    let persist = persist.clone();
    let report = report.clone();
    tokio::spawn(async move {
        match write(&persist, machine, &report).await {
            Ok(true) => crate::mike_state::cache::poke(),
            Ok(false) => {}
            Err(error) => tracing::warn!(error = %error, "database load fact not saved"),
        }
    });
}

#[cfg(test)]
#[path = "load_row_db_tests.rs"]
mod load_row_db_tests;
