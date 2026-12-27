use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use super::features::{Features, items, says_any, share_named, text};
use crate::launch::fleet::hunks::words;
use crate::launch::fleet::operator_route::{
    Asking, NEEDS, QUESTION_SET, questions, routes_to_coordinator, state,
};
use crate::launch::fleet::operator_rules::{asked_before, only_the_operator};
use crate::store::persistence::fleet::learned::OperatorNoteRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const BY_COORDINATOR: &str = "fleet_coordinator_settled_v1";
pub const BY_NAME: &str = "fleet_named_question_settled_v1";
pub const BY_OPERATOR: &str = "fleet_operator_spoke_v1";
pub const IN_HIS_WORDS: &str = "fleet_operator_answered_v1";

const CHOICES: [&str; 6] = [
    "choose",
    "prefer",
    "which look",
    "decide",
    "colour",
    "design",
];
const FLEET: [&str; 7] = [
    "task",
    "seat",
    "criterion",
    "criteria",
    "report",
    "judge",
    "accept",
];
const BLOCKS: [&str; 4] = ["blocked", "cannot", "stuck", "refuses"];
const REACHES_OUT: [&str; 5] = ["restart", "install", "server", "account", "machine"];

pub fn features(state: &Value) -> Features {
    let title = text(state, "title");
    let said = format!("{title}\n{}", text(state, "body_tail"));
    let task = words(text(state, "seat_task"));
    let rules = state
        .get("fleet_rules")
        .map(super::features::all_text)
        .unwrap_or_default();
    Features::default()
        .flag(
            "is_problem",
            text(state, "raised_through") == "problem escalation",
        )
        .count("said", said.len())
        .flag("asks", said.contains('?'))
        .flag("is_a_choice", says_any(&said, &CHOICES))
        .flag("is_about_the_fleet", says_any(&said, &FLEET))
        .flag("is_blocked", says_any(&said, &BLOCKS))
        .flag("reaches_out", says_any(&said, &REACHES_OUT))
        .number("task_words", share_named(&task, &said))
        .number("words_in_rules", share_named(&words(title), &rules))
        .count("earlier_decisions", items(state, "decisions_already_tried"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settler {
    CoordinatorByName,
    Coordinator,
    Operator,
}

fn answered_by_name(row: &OperatorNoteRow) -> Option<String> {
    let (linked, delivered) = (row.linked_at?, row.delivered_at?);
    let alone = row.spoke_at.is_none_or(|spoke| spoke > delivered);
    (delivered > linked && alone).then_some(format!("message:{}", row.linked_id?))
}

pub fn settler(row: &OperatorNoteRow) -> Option<(Settler, String)> {
    if !row.is_settled {
        return None;
    }
    if let Some(event) = answered_by_name(row) {
        return Some((Settler::CoordinatorByName, event));
    }
    let in_time = |at: Option<DateTime<Utc>>| at.filter(|at| *at <= row.updated_at);
    match (in_time(row.told_at), in_time(row.spoke_at)) {
        (Some(told), None) => {
            let answers_it = asked_before(&row.title, row.told_body.as_deref()?);
            let went_on = row.delivered_at.is_some_and(|at| at > told);
            let alone = row
                .spoke_at
                .is_none_or(|spoke| row.delivered_at.is_some_and(|at| spoke > at));
            (answers_it && went_on && alone).then_some((
                Settler::Coordinator,
                format!("fleet_event:{}", row.delivered_id?),
            ))
        }
        (told, Some(spoke)) if told.is_none_or(|told| told > spoke) => {
            Some((Settler::Operator, format!("turn:{}", row.turn_id?)))
        }
        _ => None,
    }
}

fn case(row: &OperatorNoteRow, settler: Settler, event: String) -> Case {
    let state = row.state.clone().unwrap_or_else(|| {
        state(&Asking {
            source: "operator note",
            seat: &row.seat,
            title: &row.title,
            body: &row.body,
            ..Asking::default()
        })
    });
    let is_todays = row.variant.as_deref() == Some(QUESTION_SET);
    Case {
        axis: NEEDS,
        item: format!("note:{}", row.note_uuid),
        group: fleet_group(&row.run_id),
        session_id: Some(row.session_id),
        decided_at: row.created_at,
        known_at: row
            .delivered_at
            .map_or(row.updated_at, |at| at.max(row.updated_at)),
        features: features(&state),
        target: yes_or_no(settler == Settler::Operator),
        incumbent: row
            .answer
            .filter(|_| is_todays)
            .map(|p| yes_or_no(!routes_to_coordinator(Some(p)))),
        ask: if is_todays {
            None
        } else {
            ask_of(&state, &questions())
        },
        event,
    }
}

pub fn read(rows: &[OperatorNoteRow], by: Settler) -> Found {
    let mut found = Found::default();
    for row in rows {
        found.count("questions a seat raised for the operator");
        match settler(row) {
            Some((settler, event)) if settler == by => {
                found.settled(case(row, settler, event));
            }
            Some(_) => found.count("settled by the other"),
            None => found.count("open: nothing shows who settled it"),
        }
    }
    found
}

pub async fn find(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    by: Settler,
) -> Result<Found, PersistError> {
    Ok(read(
        &persist.fleet().operator_notes_since(since).await?,
        by,
    ))
}

pub fn read_his_words(rows: &[OperatorNoteRow], said: &HashMap<i64, String>) -> Found {
    let mut found = Found::default();
    for row in rows {
        let Some((Settler::Operator, event)) = settler(row) else {
            found.count("open: the operator did not settle it first");
            continue;
        };
        if only_the_operator(&row.title, &row.body).is_some() {
            found.count("left out: a rule gives it to the operator");
            continue;
        }
        let answers_it = row
            .turn_id
            .and_then(|turn| said.get(&turn))
            .is_some_and(|words| asked_before(&row.title, words));
        if answers_it {
            found.settled(case(row, Settler::Operator, event));
        } else {
            found.count("open: what the operator wrote is not about the question");
        }
    }
    found
}

pub async fn find_his_words(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<Found, PersistError> {
    let rows = persist.fleet().operator_notes_since(since).await?;
    let turns: Vec<i64> = rows.iter().filter_map(|row| row.turn_id).collect();
    let said = persist.fleet().prompts_of_turns(&turns).await?;
    Ok(read_his_words(&rows, &said.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn note() -> OperatorNoteRow {
        OperatorNoteRow {
            note_uuid: Uuid::from_u128(1),
            session_id: 2,
            run_id: "run".into(),
            seat: "worker-T1".into(),
            title: "Which file owns the parser?".into(),
            body: "T1 and T2 both list it.".into(),
            created_at: at(100),
            is_settled: true,
            updated_at: at(400),
            told_id: Some(Uuid::from_u128(5)),
            told_at: Some(at(200)),
            told_body: Some("T1 owns the parser file.".into()),
            linked_id: None,
            linked_at: None,
            delivered_id: Some(8),
            delivered_at: Some(at(500)),
            turn_id: None,
            spoke_at: None,
            state: None,
            variant: Some(QUESTION_SET.into()),
            answer: Some(0.7),
        }
    }

    #[test]
    fn a_question_the_coordinator_answered_alone_did_not_need_the_operator() {
        let found = read(&[note()], Settler::Coordinator);
        assert_eq!(found.cases[0].target, "false");
        assert_eq!(found.cases[0].incumbent.as_deref(), Some("true"));
        assert_eq!(found.cases[0].event, "fleet_event:8");
    }

    #[test]
    fn a_question_the_operator_spoke_on_first_is_his() {
        let spoken = OperatorNoteRow {
            turn_id: Some(9),
            spoke_at: Some(at(150)),
            ..note()
        };
        assert_eq!(
            settler(&spoken),
            Some((Settler::Operator, "turn:9".to_owned()))
        );
        assert!(read(&[spoken], Settler::Coordinator).cases.is_empty());
    }

    #[test]
    fn only_an_operator_who_wrote_about_the_question_shows_it_was_his() {
        let spoken = OperatorNoteRow {
            turn_id: Some(9),
            spoke_at: Some(at(150)),
            ..note()
        };
        let read = |words: &str| {
            let said = HashMap::from([(9, words.to_owned())]);
            read_his_words(std::slice::from_ref(&spoken), &said).cases
        };
        let answered = read("The file that owns the parser is parser.rs, keep it there");
        assert_eq!(answered.len(), 1);
        assert_eq!(answered[0].target, "true");
        assert!(read("Good morning, how far is the release?").is_empty());
        let ruled = OperatorNoteRow {
            body: "It needs the password of the parser host.".into(),
            ..spoken.clone()
        };
        let said = HashMap::from([(9, "The file that owns the parser is parser.rs".to_owned())]);
        assert!(read_his_words(&[ruled], &said).cases.is_empty());
        assert!(read_his_words(&[note()], &HashMap::new()).cases.is_empty());
    }

    #[test]
    fn a_mail_or_a_silence_alone_never_settles_a_question() {
        let open = OperatorNoteRow {
            is_settled: false,
            ..note()
        };
        let silent = OperatorNoteRow {
            told_at: Some(at(900)),
            ..note()
        };
        let both = OperatorNoteRow {
            turn_id: Some(9),
            spoke_at: Some(at(300)),
            ..note()
        };
        let unrelated_mail = OperatorNoteRow {
            told_body: Some("Good work on the docs.".into()),
            ..note()
        };
        let still_blocked = OperatorNoteRow {
            delivered_id: None,
            delivered_at: None,
            ..note()
        };
        for row in [open, silent, both, unrelated_mail, still_blocked] {
            assert_eq!(settler(&row), None);
        }
    }

    #[test]
    fn an_answer_that_names_the_question_and_work_after_it_settle_it() {
        let named = OperatorNoteRow {
            linked_id: Some(Uuid::from_u128(6)),
            linked_at: Some(at(250)),
            told_body: None,
            ..note()
        };
        let found = read(std::slice::from_ref(&named), Settler::CoordinatorByName);
        assert_eq!(found.cases[0].target, "false");
        let mail = format!("message:{}", Uuid::from_u128(6));
        assert_eq!(found.cases[0].event, mail);
        let spoken_between = OperatorNoteRow {
            turn_id: Some(9),
            spoke_at: Some(at(300)),
            ..named.clone()
        };
        let no_work_after = OperatorNoteRow {
            delivered_at: None,
            ..named
        };
        for row in [spoken_between, no_work_after] {
            assert!(read(&[row], Settler::CoordinatorByName).cases.is_empty());
        }
    }
}
