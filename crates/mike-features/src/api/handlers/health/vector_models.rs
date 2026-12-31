use chrono::{DateTime, Utc};

use crate::analysis::embeddings::RecordStatus;
use crate::mike_state::Fact;
use crate::semantic::record::{RecordReport, SWEEP};
use crate::store::persistence::semantic::VectorModelRow;
use crate::web_base::capability::CapabilityState;

const ADOPT_FIX: &str = "If this machine's embedding server is the one to keep, run `mike semantic embedders adopt --execute`; otherwise point embedding.url at a server that serves the model of record";
const REBUILD_FIX: &str = "Check that the embedding workers run on a machine whose embedder is on the model of record; they re-embed these rows from their text";

#[derive(Debug, Clone, PartialEq)]
pub struct VectorModelsProbe {
    pub enabled: bool,
    pub status: RecordStatus,
    pub report: RecordReport,
}

fn base(now: DateTime<Utc>) -> Fact {
    Fact {
        id: "vector_models",
        label: "Vector models",
        state: CapabilityState::Active,
        affects_sessions: true,
        known: true,
        detail: String::new(),
        fix: String::new(),
        href: None,
        observed_at: now,
    }
}

fn degraded(detail: String, fix: &str, now: DateTime<Utc>) -> Fact {
    Fact {
        state: CapabilityState::Degraded,
        detail,
        fix: fix.to_owned(),
        ..base(now)
    }
}

fn table_line(row: &VectorModelRow, count: i64) -> String {
    format!("{}: {count} of {}", row.table_name, row.rows_total)
}

fn owed_past_sweep(row: &VectorModelRow, now: DateTime<Utc>) -> bool {
    let sweep = chrono::Duration::from_std(SWEEP).unwrap_or_else(|_| chrono::Duration::minutes(15));
    row.rows_owed > 0 && row.record_since < now - sweep
}

pub fn vector_models_fact(probe: &VectorModelsProbe, now: DateTime<Utc>) -> Option<Fact> {
    if !probe.enabled {
        return None;
    }
    if let Some(reason) = probe.status.blocked_reason()
        && !matches!(probe.status, RecordStatus::Unchecked)
    {
        return Some(degraded(
            format!("This machine writes no vectors: {reason}"),
            ADOPT_FIX,
            now,
        ));
    }
    let rows = &probe.report.vector_models;
    if probe.report.sampled_at.is_none() || rows.is_empty() {
        return Some(Fact {
            known: false,
            detail: "The vector tables have not been counted against the model of record yet"
                .to_owned(),
            ..base(now)
        });
    }
    let owed: Vec<String> = rows
        .iter()
        .filter(|row| owed_past_sweep(row, now))
        .map(|row| table_line(row, row.rows_owed))
        .collect();
    let record = &rows[0].record_model;
    if !owed.is_empty() {
        return Some(degraded(
            format!(
                "Rows readers still reach were written by a model other than {record}: {}",
                owed.join(", ")
            ),
            REBUILD_FIX,
            now,
        ));
    }
    Some(Fact {
        detail: active_detail(record, rows),
        ..base(now)
    })
}

fn active_detail(record: &str, rows: &[VectorModelRow]) -> String {
    let left_out: Vec<String> = rows
        .iter()
        .filter(|row| row.rows_other_model > row.rows_owed)
        .map(|row| table_line(row, row.rows_other_model - row.rows_owed))
        .collect();
    let mut detail = format!("Every vector readers reach was written by {record}");
    if !left_out.is_empty() {
        detail.push_str(&format!(
            "; left out of every reader, cleanup only: {}",
            left_out.join(", ")
        ));
    }
    detail
}

#[cfg(test)]
#[path = "vector_models_tests.rs"]
mod tests;
