use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

pub const REPORT_SLACK_MILLIS: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextCause {
    First,
    Compacted,
    Cleared,
}

impl ContextCause {
    pub fn as_str(self) -> &'static str {
        match self {
            ContextCause::First => "first",
            ContextCause::Compacted => "compacted",
            ContextCause::Cleared => "cleared",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "first" => Some(ContextCause::First),
            "compacted" => Some(ContextCause::Compacted),
            "cleared" => Some(ContextCause::Cleared),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientCause {
    Compacted,
    Cleared,
}

impl ClientCause {
    pub fn as_str(self) -> &'static str {
        self.cause().as_str()
    }

    pub fn cause(self) -> ContextCause {
        match self {
            ClientCause::Compacted => ContextCause::Compacted,
            ClientCause::Cleared => ContextCause::Cleared,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reporter {
    Tether,
    Proxy,
}

impl Reporter {
    pub fn as_str(self) -> &'static str {
        match self {
            Reporter::Tether => "tether",
            Reporter::Proxy => "proxy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientEvent {
    pub event_id: Uuid,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxySighting {
    pub summary_sha256: [u8; 32],
    pub root_request_id: i64,
    pub sighted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ContextRow {
    pub id: i64,
    pub began_at: DateTime<Utc>,
    pub cause: ContextCause,
    pub summary_sha256: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SightingSpan {
    pub row_id: i64,
    pub began: DateTime<Utc>,
    pub sighted: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportAt {
    pub report_id: i64,
    pub cause: ClientCause,
    pub at: DateTime<Utc>,
}

impl SightingSpan {
    fn contains(&self, at: DateTime<Utc>) -> bool {
        self.began <= at && at <= self.sighted
    }

    fn distance(&self, at: DateTime<Utc>) -> Duration {
        if at < self.began {
            self.began - at
        } else if at > self.sighted {
            at - self.sighted
        } else {
            Duration::zero()
        }
    }
}

pub fn assign(sightings: &[SightingSpan], reports: &[ReportAt]) -> Vec<(i64, Option<i64>)> {
    let mut ordered_reports: Vec<ReportAt> = reports.to_vec();
    ordered_reports.sort_by_key(|r| (r.at, r.report_id));
    let mut taken: BTreeMap<i64, i64> = BTreeMap::new();
    for report in &ordered_reports {
        if report.cause != ClientCause::Compacted {
            continue;
        }
        if let Some(row) = candidate(sightings, report.at) {
            taken.entry(row).or_insert(report.report_id);
        }
    }
    let mut out: Vec<(i64, Option<i64>)> = ordered_reports
        .iter()
        .map(|report| {
            let matched = taken
                .iter()
                .find(|(_, id)| **id == report.report_id)
                .map(|(row, _)| *row);
            (report.report_id, matched)
        })
        .collect();
    out.sort_by_key(|(id, _)| *id);
    out
}

fn candidate(sightings: &[SightingSpan], at: DateTime<Utc>) -> Option<i64> {
    let mut ordered: Vec<&SightingSpan> = sightings.iter().collect();
    ordered.sort_by_key(|s| s.row_id);
    if let Some(inside) = ordered.iter().find(|s| s.contains(at)) {
        return Some(inside.row_id);
    }
    let slack = Duration::milliseconds(REPORT_SLACK_MILLIS);
    ordered
        .into_iter()
        .filter(|s| s.distance(at) <= slack)
        .min_by_key(|s| (s.distance(at), s.row_id))
        .map(|s| s.row_id)
}

#[cfg(test)]
#[path = "contexts_tests.rs"]
mod tests;
