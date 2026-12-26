use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use super::features::{Features, items, says_any, text};
use crate::launch::fleet::decisions::stop::{QUESTION_SET, UNANSWERED, WAITING, questions};
use crate::launch::fleet::decisions::stop_trace::acted_on;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::fleet::learned::StopRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_stop_followed_v1";
pub const OWN_WORK: &str = "fleet_stop_own_work_v1";
const AGENT: &str = "agent";

const DONE: [&str; 6] = [
    "done", "complete", "finished", "reported", "landed", "passed",
];
const WAITS: [&str; 6] = ["wait", "waiting", "until", "once ", "when it", "queued"];
const ASKS: [&str; 5] = ["?", "blocked", "need you", "please confirm", "which of"];
const MORE: [&str; 5] = ["next i", "i will", "i'll", "remaining", "still to"];

fn is_true(state: &Value, key: &str) -> bool {
    state.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn features(state: &Value) -> Features {
    let said = text(state, "final_message");
    let asks = [
        "open_questions_and_mail_the_seat_sent",
        "open_questions_the_seat_asked",
    ]
    .iter()
    .map(|key| items(state, key))
    .max()
    .unwrap_or(0);
    let standing = text(state, "the_last_report");
    let pushes = state
        .get("times_sent_back_since_it_last_delivered")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    Features::default()
        .count("open_asks", asks)
        .flag("has_open_ask", asks > 0)
        .flag("a_check_runs", is_true(state, "a_check_is_running"))
        .flag(
            "check_passed",
            is_true(state, "check_passed_after_last_change"),
        )
        .flag(
            "report_awaits",
            is_true(state, "a_report_is_filed_and_awaits_its_verdict"),
        )
        .flag(
            "report_refused",
            !text(state, "last_report_refusal").is_empty(),
        )
        .flag("report_failed", standing == "failed")
        .flag("report_never_filed", standing == "never_filed")
        .flag("has_commit", !text(state, "last_commit_sha").is_empty())
        .count("earlier_pushes", pushes)
        .count("message", said.len())
        .flag("says_done", says_any(said, &DONE))
        .flag("says_waits", says_any(said, &WAITS))
        .flag("says_asks", says_any(said, &ASKS))
        .flag("says_more_to_do", says_any(said, &MORE))
        .flag("ends_with_a_question", said.trim_end().ends_with('?'))
}

pub fn by_question<'a>(
    state: &Value,
    keys: impl Iterator<Item = &'a String>,
) -> BTreeMap<String, Features> {
    let known = features(state);
    keys.map(|key| (key.clone(), known.clone())).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub is_so: bool,
    pub event: String,
    pub known_at: DateTime<Utc>,
}

fn stayed_idle_until(row: &StopRow, at: DateTime<Utc>) -> bool {
    row.acted_at.is_none_or(|acted| acted > at)
}

fn released_by_an_answer(row: &StopRow) -> Option<Shown> {
    let (question, at) = (row.open_question?, row.answered_at?);
    stayed_idle_until(row, at).then(|| Shown {
        is_so: true,
        event: format!("question:{question}"),
        known_at: at,
    })
}

fn released_by_a_reply(row: &StopRow) -> Option<Shown> {
    let (reply, at) = (row.reply_id?, row.replied_at?);
    stayed_idle_until(row, at).then(|| Shown {
        is_so: true,
        event: format!("message:{reply}"),
        known_at: at,
    })
}

fn nothing_came_before(row: &StopRow, at: DateTime<Utc>) -> bool {
    row.heard_at.is_none_or(|heard| heard > at)
}

fn went_on_by_itself(row: &StopRow) -> Option<Shown> {
    let (act, at) = (row.act_id?, row.acted_at?);
    let had_nothing_to_wait_for = !row.own_work_open && nothing_came_before(row, at);
    (row.pushed_back && had_nothing_to_wait_for).then(|| Shown {
        is_so: false,
        event: format!("fleet_event:{act}"),
        known_at: at,
    })
}

fn released_by_its_own(row: &StopRow, is_wanted: impl Fn(&str) -> bool) -> Option<Shown> {
    let (item, at) = (row.own_work_id?, row.own_work_ended_at?);
    let was_the_release = is_wanted(row.own_work_kind.as_deref()?) && nothing_came_before(row, at);
    was_the_release.then(|| Shown {
        is_so: true,
        event: format!("work_item:{item}"),
        known_at: at,
    })
}

pub fn by_its_own_work(row: &StopRow) -> Option<Shown> {
    released_by_its_own(row, |kind| kind == AGENT).or_else(|| went_on_by_itself(row))
}

pub fn waiting(row: &StopRow) -> Option<Shown> {
    released_by_an_answer(row)
        .or_else(|| released_by_a_reply(row))
        .or_else(|| released_by_its_own(row, |kind| kind != AGENT))
}

pub fn unanswered(row: &StopRow) -> Option<Shown> {
    if let Some(shown) = released_by_an_answer(row) {
        return Some(shown);
    }
    let last = row.asked.as_ref()?.last()?;
    let asks_in_words = text(&row.state, "final_message").contains('?');
    (row.open_mail == 0 && !asks_in_words).then(|| Shown {
        is_so: false,
        event: format!("question:{last}"),
        known_at: row.stopped_at,
    })
}

pub fn effective(asked: &Asked, axis: &str) -> Option<String> {
    acted_on(asked, axis)
}

fn incumbent(row: &StopRow, axis: &str) -> Option<String> {
    effective(&stored(row.answers.as_ref()?), axis)
}

fn item_of(row: &StopRow) -> String {
    let record = || format!("record:{}", row.id.unwrap_or_default());
    row.item_of_the_rule.clone().unwrap_or_else(record)
}

fn case(row: &StopRow, axis: &'static str, shown: Shown) -> Case {
    let is_todays = row.variant == QUESTION_SET;
    let has_message = !text(&row.state, "final_message").is_empty();
    Case {
        axis,
        item: item_of(row),
        group: fleet_group(&row.run_id),
        session_id: Some(row.session_id),
        decided_at: row.stopped_at,
        known_at: shown.known_at,
        features: features(&row.state),
        target: yes_or_no(shown.is_so),
        incumbent: incumbent(row, axis).filter(|_| is_todays),
        ask: if is_todays {
            None
        } else {
            ask_of(&row.state, &questions(has_message))
        },
        event: shown.event,
    }
}

pub fn read_own_work(rows: &[StopRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        let is_by_rule = row.item_of_the_rule.is_some();
        found.count(if is_by_rule {
            "waits for an agent by rule"
        } else {
            "stops asked about"
        });
        match by_its_own_work(row) {
            Some(shown) => found.settled(case(row, WAITING, shown)),
            None if is_by_rule && row.heard_at.is_some() => {
                found.count("by rule, open: a mail came before the agent ended");
            }
            None if is_by_rule => found.count("by rule, open: the agent has not ended the stop"),
            None => {
                found.count("open: no agent of the seat ended the stop, and it did not go on alone")
            }
        }
    }
    found
}

pub fn read(rows: &[StopRow]) -> Found {
    let mut found = Found::default();
    for row in rows.iter().filter(|row| row.item_of_the_rule.is_none()) {
        found.count("stops asked about");
        match waiting(row) {
            Some(shown) => found.settled(case(row, WAITING, shown)),
            None => found.count("open: nothing shows whether the seat waited"),
        }
        match unanswered(row) {
            Some(shown) => found.settled(case(row, UNANSWERED, shown)),
            None => found.count("open: no question of the seat settles it"),
        }
    }
    found
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    source: &str,
) -> Result<Found, PersistError> {
    let rows = persist.fleet().stops_since(since).await?;
    let mut found = if source == OWN_WORK {
        read_own_work(&rows)
    } else {
        read(&rows)
    };
    let records: Vec<i64> = rows.iter().filter_map(|row| row.id).collect();
    let named = persist.fleet().items_of_records(&records).await?;
    for case in &mut found.cases {
        let item = named
            .iter()
            .find(|(record, key, _)| case.item == format!("record:{record}") && key == case.axis);
        if let Some((_, _, item)) = item {
            case.item.clone_from(item);
        }
    }
    Ok(found)
}

#[cfg(test)]
#[path = "stop_tests.rs"]
mod tests;
