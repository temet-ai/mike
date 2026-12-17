use crate::store::persistence::state::workers::WorkerRow;
use crate::web_base::capability::{CapabilityRow, CapabilityState};
use crate::worker_state::Skip;

const ID: &str = "memory_keeper";
const LABEL: &str = "Work thread cards";

fn row(state: CapabilityState, detail: String, fix: &str) -> CapabilityRow {
    CapabilityRow {
        id: ID,
        label: LABEL,
        state,
        detail,
        fix: fix.to_owned(),
    }
}

fn at_text(at: Option<chrono::DateTime<chrono::Utc>>) -> String {
    at.map_or_else(|| "an unknown time".to_owned(), |at| at.to_string())
}

fn not_started() -> CapabilityRow {
    row(
        CapabilityState::Inert,
        "The memory_keeper toggle is on but the card worker has not started yet; it checks the toggle every 2 seconds".to_owned(),
        "Wait a few seconds and reload; if it stays inert, check the mike log",
    )
}

fn first_pass_pending() -> CapabilityRow {
    row(
        CapabilityState::Active,
        "The card worker is running and has not finished its first pass yet".to_owned(),
        "",
    )
}

fn failed_row(worker: &WorkerRow) -> CapabilityRow {
    let error = worker.last_error.as_deref().unwrap_or("no error was kept");
    row(
        CapabilityState::Degraded,
        format!(
            "The last card build failed at {}: {error}. Cards keep their previous text",
            at_text(worker.last_finished_at)
        ),
        "Check the mike log for memory_keeper errors and the database connection",
    )
}

fn skipped_row(worker: &WorkerRow) -> CapabilityRow {
    let skip = worker.last_skip.as_deref().unwrap_or("");
    if skip == Skip::LeaseHeldElsewhere.as_str() {
        return row(
            CapabilityState::Inert,
            format!(
                "Another machine holds the memory_keeper_cards lease and builds the cards (checked at {})",
                at_text(worker.updated_at.or(worker.last_started_at))
            ),
            "",
        );
    }
    if skip == Skip::BreakerOpen.as_str() {
        return failed_row(worker);
    }
    match worker.last_refusal() {
        Some(refusal) if refusal.skip.is_admission_refusal() => row(
            CapabilityState::Inert,
            format!(
                "This machine may not build the cards now: {} (checked at {})",
                refusal.in_words(),
                at_text(worker.updated_at.or(worker.last_started_at))
            ),
            "",
        ),
        _ => not_started(),
    }
}

fn finished_row(worker: &WorkerRow, empty: bool) -> CapabilityRow {
    let at = at_text(worker.last_finished_at);
    let detail = if empty {
        format!("Last pass at {at}: no card needed rebuilding")
    } else {
        format!("Last pass at {at}: rebuilt cards from changed threads")
    };
    row(CapabilityState::Active, detail, "")
}

fn running_row(worker: &WorkerRow) -> CapabilityRow {
    match worker.last_outcome.as_deref() {
        Some("ran") => finished_row(worker, false),
        Some("ran_empty") => finished_row(worker, true),
        Some("failed") => failed_row(worker),
        Some("skipped") => skipped_row(worker),
        Some("started") if worker.last_finished_at.is_some() => {
            finished_row(worker, worker.last_error.is_none())
        }
        Some("started") => first_pass_pending(),
        _ => not_started(),
    }
}

pub fn capability_row(
    persistence: bool,
    enabled: bool,
    worker: Option<&WorkerRow>,
) -> CapabilityRow {
    if !persistence {
        return row(
            CapabilityState::Off,
            "Persistence is off, so there are no work threads to build cards for".to_owned(),
            "",
        );
    }
    if !enabled {
        return row(
            CapabilityState::Off,
            "The memory_keeper toggle is off, so no work thread cards are built".to_owned(),
            "Turn on Work thread cards at /settings",
        );
    }
    worker.map_or_else(not_started, running_row)
}
