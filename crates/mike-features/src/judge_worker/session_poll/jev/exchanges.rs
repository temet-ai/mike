use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::point_evidence::numbers::{Numbers, flag, size};
use crate::point_evidence::wording;
use crate::store::persistence::PersistHandle;

const SQL: &str = include_str!("exchanges.sql");
const OPERATOR: &str = "operator";
const LAUNCHER: &str = "launcher";

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Exchange {
    pub turn_id: i64,
    pub opened_by: Option<String>,
    pub prompt_kind: Option<String>,
    pub message: String,
    pub closed: bool,
    pub closing_reply: Option<String>,
    pub missing: Option<String>,
}

pub async fn load(
    persist: &PersistHandle,
    session_id: i64,
    at: DateTime<Utc>,
) -> Option<Vec<Exchange>> {
    crate::metrics::time_db("session_exchanges", async {
        sqlx::query_as::<_, Exchange>(SQL)
            .bind(session_id)
            .bind(at)
            .fetch_all(persist.pool())
            .await
    })
    .await
    .map_err(
        |error| tracing::warn!(%error, session_id, "the exchanges of a session could not be read"),
    )
    .ok()
}

impl Exchange {
    pub fn sender(&self) -> String {
        match (self.prompt_kind.as_deref(), self.opened_by.as_deref()) {
            (Some("genuine"), _) | (None, None) => OPERATOR.to_owned(),
            (Some(kind), _) => kind.replace('-', " "),
            (None, Some(by)) => by.to_owned(),
        }
    }

    pub fn why_no_reply(&self) -> &'static str {
        match self.missing.as_deref() {
            _ if !self.closed => "the turn is still open",
            Some("still_working") => "the next message came while it worked",
            Some("cut_off") => "it was cut off",
            Some("said_nothing") => "it ended without a word",
            _ => "none was captured",
        }
    }

    pub fn asks(&self) -> bool {
        [OPERATOR, LAUNCHER].contains(&self.sender().as_str())
    }

    pub fn facts(&self) -> Value {
        let mut facts = json!({ "from": self.sender() });
        if self.asks() {
            facts["message"] = json!(self.message);
        }
        match &self.closing_reply {
            Some(reply) => facts["closing_reply"] = json!(reply),
            None => facts["no_closing_reply"] = json!(self.why_no_reply()),
        }
        facts
    }
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

pub fn numbers(exchanges: &[Exchange]) -> Numbers {
    let asks: Vec<&Exchange> = exchanges.iter().filter(|e| e.asks()).collect();
    let replies: Vec<&str> = exchanges
        .iter()
        .filter_map(|e| e.closing_reply.as_deref())
        .collect();
    let unanswered = asks.iter().filter(|e| e.closing_reply.is_none()).count();
    let last_ask = asks.last().map_or("", |e| e.message.as_str());
    let last_reply = replies.last().copied().unwrap_or_default();
    let ends_answered = exchanges.last().is_some_and(|e| e.closing_reply.is_some());
    let asked: usize = asks.iter().map(|e| chars(&e.message)).sum();
    let replied: usize = replies.iter().map(|reply| chars(reply)).sum();
    [
        ("asks", size(asks.len())),
        ("asks_size", size(asked)),
        ("replies", size(replies.len())),
        ("replies_size", size(replied)),
        ("asks_without_reply", size(unanswered)),
        ("last_ask_size", size(chars(last_ask))),
        ("last_reply_size", size(chars(last_reply))),
        ("last_ask_is_negated", flag(wording::is_negated(last_ask))),
        (
            "last_reply_ends_on_question",
            flag(last_reply.trim_end().ends_with('?')),
        ),
        ("ends_answered", flag(ends_answered)),
    ]
    .into_iter()
    .map(|(name, value)| (format!("said.{name}"), json!(value)))
    .collect()
}

#[cfg(test)]
#[path = "exchanges_tests.rs"]
mod tests;
