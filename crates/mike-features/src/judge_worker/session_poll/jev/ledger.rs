use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::store::persistence::PersistHandle;

const SQL: &str = include_str!("ledger.sql");

#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct Ledger {
    pub launcher: Option<String>,
    pub kind: Option<String>,
    pub operator_prompts: i64,
    pub turns: i64,
    pub ended_on: Option<String>,
    pub wait_backing: Option<String>,
    pub stopped: bool,
    pub last_checks: i32,
    pub last_checks_failed: i32,
    pub open_promises: i64,
    pub commits: i64,
    pub edits: i64,
    pub tool_calls: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOpen {
    ChecksFail,
    AsksTheOperator,
    WorkStillRuns,
    PromiseOpen,
    CutShort,
}

impl LeftOpen {
    const ALL: [Self; 5] = [
        Self::ChecksFail,
        Self::AsksTheOperator,
        Self::WorkStillRuns,
        Self::PromiseOpen,
        Self::CutShort,
    ];

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|what| what.code() == code)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::ChecksFail => "the last checks failed",
            Self::AsksTheOperator => "it ends on a question to the operator",
            Self::WorkStillRuns => "work it started still runs",
            Self::PromiseOpen => "it promises something it did not do",
            Self::CutShort => "the last turn was cut short",
        }
    }
}

pub async fn load(persist: &PersistHandle, session_id: i64, at: DateTime<Utc>) -> Option<Ledger> {
    crate::metrics::time_db("session_ledger", async {
        sqlx::query_as::<_, Ledger>(SQL)
            .bind(session_id)
            .bind(at)
            .fetch_optional(persist.pool())
            .await
    })
    .await
    .map_err(|error| tracing::warn!(%error, session_id, "session ledger could not be read"))
    .ok()
    .flatten()
}

fn count(value: i64) -> usize {
    usize::try_from(value).unwrap_or_default()
}

impl Ledger {
    pub fn left_open(&self) -> Vec<LeftOpen> {
        let ended = |on: &str| self.ended_on.as_deref() == Some(on);
        let runs = ended("promise_or_wait") && self.wait_backing.as_deref() == Some("work_item");
        [
            (self.last_checks_failed > 0, LeftOpen::ChecksFail),
            (
                ended("question") || ended("handback"),
                LeftOpen::AsksTheOperator,
            ),
            (runs, LeftOpen::WorkStillRuns),
            (self.open_promises > 0 && !runs, LeftOpen::PromiseOpen),
            (self.stopped, LeftOpen::CutShort),
        ]
        .into_iter()
        .filter_map(|(holds, what)| holds.then_some(what))
        .collect()
    }

    pub fn facts(&self) -> Value {
        let open: Vec<&str> = self.left_open().into_iter().map(LeftOpen::code).collect();
        json!({
            "started_by": self.launcher,
            "kind": self.kind,
            "operator_prompts": self.operator_prompts,
            "commits": self.commits,
            "files_edited": self.edits,
            "tool_calls": self.tool_calls,
            "last_checks_run": self.last_checks,
            "last_checks_failed": self.last_checks_failed,
            "left_open": open,
        })
    }

    pub fn numbers(&self) -> Numbers {
        let mut numbers = Map::new();
        let mut put = |name: &str, value: f64| {
            numbers.insert(name.to_owned(), json!(value));
        };
        let open = self.left_open();
        put(
            "started_by_a_person",
            flag(self.launcher.as_deref() == Some("person")),
        );
        put("operator_prompts", size(count(self.operator_prompts)));
        put("turns", size(count(self.turns)));
        put("commits", size(count(self.commits)));
        put("edits", size(count(self.edits)));
        put("tool_calls", size(count(self.tool_calls)));
        put("checks_ran", flag(self.last_checks > 0));
        put("checks_failed", flag(open.contains(&LeftOpen::ChecksFail)));
        put("asks", flag(open.contains(&LeftOpen::AsksTheOperator)));
        put("still_runs", flag(open.contains(&LeftOpen::WorkStillRuns)));
        put("promise_open", flag(open.contains(&LeftOpen::PromiseOpen)));
        put("cut_short", flag(open.contains(&LeftOpen::CutShort)));
        put("reports", flag(self.ended_on.as_deref() == Some("report")));
        numbers
    }
}
