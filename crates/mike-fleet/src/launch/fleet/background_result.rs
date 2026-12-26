use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::store::persistence::fleet::{BackgroundEnd, TreeResultRow};
use crate::work_items::parse::{after_bash_launch, result_text};

pub fn launched_in_background(row: &TreeResultRow) -> bool {
    row.content
        .as_ref()
        .is_some_and(|c| after_bash_launch(result_text(c).trim_start()).is_some())
}

pub fn completion_unknown(row: &TreeResultRow) -> bool {
    row.finished_at.is_none() && launched_in_background(row)
}

fn settle_one(mut row: TreeResultRow, ends: &BTreeMap<i64, &BackgroundEnd>) -> TreeResultRow {
    if !launched_in_background(&row) {
        return row;
    }
    match ends.get(&row.use_id) {
        Some(end) if end.state != "running" && end.finished_at.is_some() => {
            row.finished_at = end.finished_at;
            row.is_error = Some(end.state != "completed");
        }
        _ => {
            row.finished_at = None;
            row.is_error = None;
        }
    }
    row
}

pub fn settle_background(
    rows: Vec<TreeResultRow>,
    ends: &[BackgroundEnd],
    _now: DateTime<Utc>,
) -> Vec<TreeResultRow> {
    let by_use: BTreeMap<i64, &BackgroundEnd> = ends.iter().map(|e| (e.use_id, e)).collect();
    rows.into_iter()
        .map(|row| settle_one(row, &by_use))
        .collect()
}
