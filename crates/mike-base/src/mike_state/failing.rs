use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

pub use super::same_reason::same_reason;

pub const IN_A_ROW: u32 = 3;
pub const APART: TimeDelta = TimeDelta::hours(1);
const REPORT_LINE: &str = "full report:";

pub fn report_path(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix(REPORT_LINE)
        .map(str::trim)
        .filter(|path| !path.is_empty())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ended: String,
    pub text: String,
}

impl Reason {
    pub fn new(ended: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            ended: ended.into(),
            text: text.into(),
        }
    }

    pub fn lines_of(error: &str) -> Vec<Self> {
        error
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(|line| Self::new("", line))
            .collect()
    }

    fn same_as(&self, other: &Self) -> bool {
        self.ended == other.ended && same_reason(&self.text) == same_reason(&other.text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repeated {
    #[serde(flatten)]
    pub reason: Reason,
    pub times: u32,
    pub since: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
}

impl Repeated {
    fn first(reason: &Reason, at: DateTime<Utc>) -> Self {
        Self {
            reason: reason.clone(),
            times: 1,
            since: at,
            last_at: at,
        }
    }

    fn again(&self, reason: &Reason, at: DateTime<Utc>) -> Self {
        Self {
            reason: reason.clone(),
            times: self.times.saturating_add(1),
            since: self.since,
            last_at: at,
        }
    }

    fn is_raised(&self) -> bool {
        self.times >= IN_A_ROW && self.last_at - self.since >= APART
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub latest: Vec<Repeated>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub raised: Vec<Repeated>,
}

impl Failing {
    pub fn after(before: &Self, reasons: &[Reason], at: DateTime<Utc>) -> Self {
        let mut latest: Vec<Repeated> = Vec::new();
        for reason in reasons {
            if latest.iter().any(|seen| seen.reason.same_as(reason)) {
                continue;
            }
            let held = before.latest.iter().find(|r| r.reason.same_as(reason));
            latest.push(held.map_or_else(
                || Repeated::first(reason, at),
                |held| held.again(reason, at),
            ));
        }
        let mut raised = before.raised.clone();
        for now in latest.iter().filter(|now| now.is_raised()) {
            match raised.iter_mut().find(|r| r.reason.same_as(&now.reason)) {
                Some(held) => held.clone_from(now),
                None => raised.push(now.clone()),
            }
        }
        Self {
            first_at: before.first_at.or(Some(at)),
            last_at: Some(at),
            latest,
            raised,
        }
    }

    pub fn is_failing(&self) -> bool {
        self.first_at.is_some()
    }

    pub fn shown(&self) -> Vec<Repeated> {
        let mut shown: Vec<Repeated> = self
            .raised
            .iter()
            .filter(|raised| self.latest_has(raised))
            .cloned()
            .collect();
        if shown.is_empty() {
            shown.clone_from(&self.raised);
        }
        shown.sort_by_key(|repeated| std::cmp::Reverse(repeated.times));
        shown
    }

    pub fn differing_latest(&self) -> Vec<Reason> {
        if self.raised.iter().any(|raised| self.latest_has(raised)) {
            return Vec::new();
        }
        self.latest.iter().map(|now| now.reason.clone()).collect()
    }

    fn latest_has(&self, raised: &Repeated) -> bool {
        self.latest
            .iter()
            .any(|now| now.reason.same_as(&raised.reason))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PassKind {
    Event,
    Scheduled,
}

impl PassKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::Scheduled => "scheduled",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerFailing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<Failing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scheduled: Option<Failing>,
}

impl WorkerFailing {
    pub fn finished(&mut self, kind: PassKind, error: Option<&str>, at: DateTime<Utc>) {
        let held = match kind {
            PassKind::Event => &mut self.event,
            PassKind::Scheduled => &mut self.scheduled,
        };
        *held = error.map(|error| {
            Failing::after(&held.take().unwrap_or_default(), &worker_reasons(error), at)
        });
    }

    pub fn kinds(&self) -> impl Iterator<Item = (PassKind, &Failing)> {
        [
            (PassKind::Scheduled, self.scheduled.as_ref()),
            (PassKind::Event, self.event.as_ref()),
        ]
        .into_iter()
        .filter_map(|(kind, failing)| Some((kind, failing?)))
    }
}

fn worker_reasons(error: &str) -> Vec<Reason> {
    let reasons = Reason::lines_of(error);
    if reasons.is_empty() {
        return vec![Reason::new("", "it gave no reason")];
    }
    reasons
}

#[cfg(test)]
#[path = "failing_tests.rs"]
mod tests;
