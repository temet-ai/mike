pub mod conversation;
pub mod fold;
pub mod messages;
pub mod reading;
pub mod render;
#[cfg(test)]
mod tests;
pub mod thread;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::steerer::checklist_point::{self, Status};
use crate::store::persistence::PersistError;
use crate::store::persistence::scoped_work::checkpoints::{Checkpoint, NewCheckpoint};

pub const MAX_BYTES: usize = 40_960;
pub const SETTLED_AT: f64 = 0.8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    pub request_id: i64,
    pub ord: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Judged {
    pub request_id: i64,
    pub phase: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    pub call: i64,
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Decision(i64),
    Input(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Because {
    OperatorCorrection,
    Rubric,
}

impl Because {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OperatorCorrection => "operator_correction",
            Self::Rubric => "rubric",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedAgain {
    pub because: Because,
    pub input: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Broken {
    pub input: i64,
    pub probability: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    pub inferred: bool,
    pub listed: bool,
    pub settled: bool,
    pub status: Option<Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probability: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opened_again: Option<OpenedAgain>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broken: Option<Broken>,
}

impl Item {
    pub fn open(&self) -> bool {
        self.listed && !self.settled
    }

    pub fn is_rule(&self) -> bool {
        checklist_point::is_rule(&self.text)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Assessment {
    #[serde(skip)]
    pub version: i32,
    #[serde(skip)]
    pub through: Place,
    #[serde(skip)]
    pub through_ask_id: Option<i64>,
    #[serde(skip)]
    pub turn_id: Option<i64>,
    #[serde(skip)]
    pub rubric: String,
    pub from_request: i64,
    pub seen_at: DateTime<Utc>,
    pub judged: Option<Judged>,
    pub later: Vec<Passed>,
    pub items: Vec<Item>,
    pub not_added: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<conversation::Written>,
}

impl Assessment {
    pub fn starting(from_request: i64, at: DateTime<Utc>) -> Self {
        Self {
            through: Place {
                request_id: from_request - 1,
                ord: i32::MAX,
            },
            from_request,
            seen_at: at,
            ..Self::default()
        }
    }

    pub fn saved(row: &Checkpoint) -> Result<Self, PersistError> {
        let body: Self = serde_json::from_value(row.body.clone()).map_err(|e| {
            PersistError::DataInvariant(format!("assessment version {}: {e}", row.version))
        })?;
        Ok(Self {
            version: row.version,
            through: Place {
                request_id: row.through_request_id,
                ord: row.through_ord,
            },
            through_ask_id: row.through_ask_id,
            turn_id: row.turn_id,
            rubric: row.rubric.clone(),
            ..body
        })
    }

    pub fn covers(&self, judged: Judged) -> bool {
        judged.request_id < self.through.request_id
            || self.judged.is_some_and(|last| judged <= last)
    }

    pub fn open_items(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.open())
    }

    pub fn shows_items(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.listed && !item.text.is_empty())
    }

    fn body(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    fn bytes(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |body| body.len())
    }

    pub fn fit(&mut self) {
        for settled in [true, false] {
            for at in 0..self.items.len() {
                if self.bytes() <= MAX_BYTES {
                    return;
                }
                if self.items[at].settled == settled {
                    self.items[at].words = None;
                }
            }
        }
    }

    pub fn to_save(&self, model: &str, read_calls: Vec<i64>) -> NewCheckpoint {
        NewCheckpoint {
            turn_id: self.turn_id,
            through_request_id: self.through.request_id,
            through_ord: self.through.ord,
            through_ask_id: self.through_ask_id,
            rubric: self.rubric.clone(),
            model: model.to_owned(),
            conversation: None,
            read_calls,
            body: self.body(),
        }
    }
}
