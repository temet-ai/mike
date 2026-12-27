use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::example::{Case, Found, fleet_group};
use super::features::{Features, items, says_any, share_named, text};
use crate::launch::fleet::decisions::wake::{WAKE_QUESTION, acted_on, compose};
use crate::launch::fleet::hunks::words;
use crate::llm::decisions::point::Asked;
use crate::store::persistence::fleet::learned::AnsweredMailRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_sender_released_v1";
const IDLE_BEFORE: Duration = Duration::seconds(30);
const RESUMED_WITHIN: Duration = Duration::minutes(3);

const REQUESTS: [&str; 6] = [
    "?",
    "please",
    "can you",
    "could you",
    "need you",
    "let me know",
];
const NEWS: [&str; 6] = [
    "fyi",
    "landed",
    "committed",
    "heads up",
    "no action",
    "for your information",
];
const TROUBLE: [&str; 5] = ["broke", "fails", "conflict", "wrong", "red"];

pub const HELD: &str = "not_yet";

pub fn in_effect(asked: &Asked) -> Option<String> {
    let reached = acted_on(asked, compose(asked).0)?;
    Some(if reached == "wake" {
        reached
    } else {
        HELD.to_owned()
    })
}

fn known_flag(state: &Value, key: &str) -> Option<bool> {
    state.get(key).and_then(Value::as_bool)
}

fn known_count(state: &Value, key: &str) -> usize {
    state.get(key).and_then(Value::as_u64).unwrap_or(0) as usize
}

pub fn features(state: &Value) -> Features {
    let said = text(state, "message");
    let task = words(&format!(
        "{} {}",
        text(state, "seat_task"),
        text(state, "seat_task_brief")
    ));
    Features::default()
        .count("message", said.len())
        .flag("asks", says_any(said, &REQUESTS))
        .flag("is_news", says_any(said, &NEWS))
        .flag("is_trouble", says_any(said, &TROUBLE))
        .number("task_words_in_message", share_named(&task, said))
        .count("owned_files", items(state, "seat_owned_files"))
        .known(
            "sender_waits_for_seat",
            known_flag(state, "sender_task_waits_for_the_seats_task"),
        )
        .known(
            "seat_waits_for_sender",
            known_flag(state, "seat_task_waits_for_the_senders_task"),
        )
        .known("seat_is_working", known_flag(state, "seat_is_working"))
        .count(
            "idle_minutes",
            known_count(state, "minutes_since_the_seats_last_step"),
        )
        .count("unread", known_count(state, "unread_messages"))
        .flag(
            "is_repeat",
            known_count(state, "same_message_sent_before") > 0,
        )
}

pub fn released_its_sender(row: &AnsweredMailRow) -> bool {
    let (Some(stopped), Some(resumed)) = (row.sender_stopped_at, row.sender_resumed_at) else {
        return false;
    };
    stopped >= row.queued_at
        && row.replied_at - stopped >= IDLE_BEFORE
        && resumed - row.replied_at <= RESUMED_WITHIN
        && row.was_blocked
}

fn case(row: &AnsweredMailRow) -> Case {
    let state = row
        .state
        .clone()
        .unwrap_or_else(|| json!({"message": row.body, "message_from": row.sender_seat}));
    Case {
        axis: WAKE_QUESTION,
        item: format!("message:{}", row.message_uuid),
        group: fleet_group(&row.run_id),
        session_id: Some(row.to_session_id),
        decided_at: row.queued_at,
        known_at: row.sender_resumed_at.unwrap_or(row.replied_at),
        features: features(&state),
        target: "wake".to_owned(),
        incumbent: row.answer.clone(),
        ask: None,
        event: format!("message:{}", row.reply_id),
    }
}

pub fn read(rows: &[AnsweredMailRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("messages between seats that got a reply");
        if released_its_sender(row) {
            found.settled(case(row));
        } else {
            found.count("open: nothing shows that the sender depended on the reply");
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().answered_mail_since(since).await?))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn answered() -> AnsweredMailRow {
        AnsweredMailRow {
            message_id: 1,
            message_uuid: Uuid::from_u128(1),
            body: "Which type do you export?".into(),
            queued_at: at(100),
            to_session_id: 2,
            run_id: "run".into(),
            sender_seat: "worker-T2".into(),
            reply_id: Uuid::from_u128(9),
            replied_at: at(300),
            sender_stopped_at: Some(at(110)),
            sender_resumed_at: Some(at(320)),
            was_blocked: true,
            state: None,
            variant: None,
            answer: None,
        }
    }

    #[test]
    fn a_sender_that_sat_idle_until_the_reply_needed_the_seat_woken() {
        let found = read(&[answered()]);
        assert_eq!(found.cases.len(), 1);
        assert_eq!(found.cases[0].target, "wake");
        let reply = format!("message:{}", Uuid::from_u128(9));
        assert_eq!(found.cases[0].event, reply);
        assert_eq!(found.cases[0].features.get("asks"), Some(1.0));
    }

    #[test]
    fn both_ways_to_hold_a_message_are_one_answer() {
        let said = |picked: &str, p: f64| {
            let answers = json!({WAKE_QUESTION: {
                "type": "choice", "choice": picked, "probabilities": {picked: p}}});
            in_effect(&super::super::composers::stored(&answers))
        };
        assert_eq!(said("unrelated", 0.8).as_deref(), Some(HELD));
        assert_eq!(said("not_yet", 0.8).as_deref(), Some(HELD));
        assert_eq!(said("unrelated", 0.4).as_deref(), Some("wake"));
    }

    #[test]
    fn a_sender_that_went_on_working_or_never_came_back_shows_nothing() {
        let busy = AnsweredMailRow {
            sender_stopped_at: Some(at(290)),
            ..answered()
        };
        let gone = AnsweredMailRow {
            sender_resumed_at: None,
            ..answered()
        };
        let idle_already = AnsweredMailRow {
            sender_stopped_at: Some(at(50)),
            ..answered()
        };
        let only_idle = AnsweredMailRow {
            was_blocked: false,
            ..answered()
        };
        assert!(
            read(&[busy, gone, idle_already, only_idle])
                .cases
                .is_empty()
        );
    }

    #[test]
    fn what_was_not_recorded_about_the_seat_is_missing_rather_than_no() {
        let features = features(&json!({"message": "fyi"}));
        assert_eq!(features.get("missing:seat_is_working"), Some(1.0));
        assert_eq!(features.get("seat_is_working"), None);
    }
}
