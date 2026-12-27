use std::path::Path;

use chrono::{DateTime, Utc};
use serde_json::json;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group};
use super::wake::{HELD, features, in_effect};
use crate::launch::fleet::decisions::wake::{QUESTION_SET, WAKE_QUESTION, questions};
use crate::launch::fleet::decisions::wake_rules::rule_on_the_text;
use crate::store::persistence::fleet::outcomes::WokenTurnRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "fleet_woken_turn_v1";
const WAKE: &str = "wake";
const SAID_OF_MANY: [&str; 7] = [
    "mod.rs",
    "lib.rs",
    "main.rs",
    "index.ts",
    "README.md",
    "AGENTS.md",
    "Cargo.toml",
];

fn names(message: &str, path: &str) -> bool {
    let file = Path::new(path).file_name().and_then(|name| name.to_str());
    message.contains(path)
        || file.is_some_and(|file| {
            file.contains('.') && !SAID_OF_MANY.contains(&file) && message.contains(file)
        })
}

fn holds_a_named_file(message: &str, paths: Option<&Vec<String>>) -> bool {
    paths.is_some_and(|paths| paths.iter().any(|path| names(message, path)))
}

fn acted_on_at_once(row: &WokenTurnRow) -> Option<(&'static str, i64, DateTime<Utc>)> {
    let (event, at) = (row.commit_event?, row.committed_at?);
    holds_a_named_file(&row.body, row.paths.as_ref()).then_some((WAKE, event, at))
}

fn used_only_later(row: &WokenTurnRow) -> Option<(&'static str, i64, DateTime<Utc>)> {
    let (event, at) = (row.later_event?, row.later_at?);
    let woke_for_nothing = row.tool_call_count == 0 && row.other_mail == 0;
    (woke_for_nothing && holds_a_named_file(&row.body, row.later_paths.as_ref()))
        .then_some((HELD, event, at))
}

fn case(row: &WokenTurnRow, (target, event, at): (&str, i64, DateTime<Utc>)) -> Case {
    let is_todays = row.variant.as_deref() == Some(QUESTION_SET);
    let state = row
        .state
        .clone()
        .unwrap_or_else(|| json!({"message": row.body, "message_from": row.sender_seat}));
    let answers = row.answers.as_ref().filter(|_| is_todays);
    Case {
        axis: WAKE_QUESTION,
        item: format!("message:{}", row.message_uuid),
        group: fleet_group(&row.run_id),
        session_id: Some(row.session_id),
        decided_at: row.queued_at,
        known_at: at,
        features: features(&state),
        target: target.to_owned(),
        incumbent: answers.and_then(|answers| in_effect(&stored(answers))),
        ask: ask_of(&state, &questions()),
        event: format!("change_event:{event}"),
    }
}

fn settled_without_the_model(row: &WokenTurnRow) -> Option<&'static str> {
    let Some(files) = &row.task_files else {
        return Some("left out: the files of the seat's task are not known");
    };
    let is_ruled = row.sender_blocked || rule_on_the_text(files, &row.body).is_some();
    is_ruled.then_some("left out: a rule wakes the seat for this message")
}

pub fn read(rows: &[WokenTurnRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("messages that woke a seat");
        if let Some(why) = settled_without_the_model(row) {
            found.count(why);
            continue;
        }
        match acted_on_at_once(row).or_else(|| used_only_later(row)) {
            Some(shown) => found.settled(case(row, shown)),
            None if row.tool_call_count == 0 => {
                found.count("open: the seat did nothing, which alone proves nothing");
            }
            None => found.count("open: no commit holds a file the message names"),
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().woken_turns_since(since).await?))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn woken() -> WokenTurnRow {
        WokenTurnRow {
            message_uuid: Uuid::from_u128(1),
            body: "parser.rs exports Token now.".into(),
            queued_at: at(100),
            session_id: 2,
            run_id: "run".into(),
            sender_seat: "worker-T2".into(),
            turn_id: 9,
            closed_at: at(200),
            tool_call_count: 0,
            other_mail: 0,
            commit_event: None,
            committed_at: None,
            paths: None,
            later_event: None,
            later_at: None,
            later_paths: None,
            sender_blocked: false,
            state: None,
            variant: None,
            answers: None,
            task_files: Some(vec!["src/writer.rs".into()]),
        }
    }

    fn used_later() -> WokenTurnRow {
        WokenTurnRow {
            later_event: Some(8),
            later_at: Some(at(900)),
            later_paths: Some(vec!["src/parser.rs".into()]),
            ..woken()
        }
    }

    #[test]
    fn a_seat_that_landed_the_named_file_in_that_turn_had_to_wake() {
        let landed = WokenTurnRow {
            tool_call_count: 4,
            commit_event: Some(7),
            committed_at: Some(at(150)),
            paths: Some(vec!["src/parser.rs".into()]),
            ..woken()
        };
        let found = read(&[landed]);
        assert_eq!(found.cases[0].target, "wake");
        assert_eq!(found.cases[0].event, "change_event:7");
        assert_eq!(
            found.cases[0].features.get("missing:seat_is_working"),
            Some(1.0)
        );
    }

    #[test]
    fn a_message_used_only_in_a_later_turn_could_have_waited() {
        let found = read(&[used_later()]);
        assert_eq!(found.cases[0].target, HELD);
        assert_eq!(found.cases[0].known_at, at(900));
    }

    #[test]
    fn a_wake_with_no_work_proves_nothing_alone() {
        let blocked = WokenTurnRow {
            sender_blocked: true,
            ..used_later()
        };
        let two_mails = WokenTurnRow {
            other_mail: 1,
            ..used_later()
        };
        let another_file = WokenTurnRow {
            later_paths: Some(vec!["src/writer.rs".into()]),
            ..used_later()
        };
        assert!(
            read(&[woken(), blocked, two_mails, another_file])
                .cases
                .is_empty()
        );
    }

    #[test]
    fn a_message_a_rule_wakes_the_seat_for_is_no_case_for_the_model() {
        let of = |body: &str, files: Option<Vec<String>>| WokenTurnRow {
            body: body.into(),
            task_files: files,
            ..used_later()
        };
        let owned = || Some(vec!["src/parser.rs".to_owned()]);
        assert_eq!(
            read(&[of("parser.rs exports Token now.", owned())])
                .cases
                .len(),
            1
        );
        for ruled in [
            of("src/parser.rs exports Token now.", owned()),
            of("Hold off on parser.rs for now.", owned()),
            of("parser.rs exports Token now.", None),
        ] {
            assert!(
                read(std::slice::from_ref(&ruled)).cases.is_empty(),
                "{}",
                ruled.body
            );
        }
    }

    #[test]
    fn a_file_name_many_folders_share_names_nothing() {
        assert!(!names("see mod.rs", "src/parser/mod.rs"));
        assert!(names("see src/parser/mod.rs", "src/parser/mod.rs"));
    }
}
