use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Value, json};

use super::features::Features;
use crate::store::persistence::fleet::learned::SeatOfRun;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const FLEET: &str = "fleet:";

#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    pub axis: &'static str,
    pub item: String,
    pub group: String,
    pub session_id: Option<i64>,
    pub decided_at: DateTime<Utc>,
    pub known_at: DateTime<Utc>,
    pub features: Features,
    pub target: String,
    pub incumbent: Option<String>,
    pub ask: Option<Value>,
    pub event: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub cases: Vec<Case>,
    pub ruled_out: Vec<Case>,
    pub read_here: Option<BTreeSet<String>>,
    pub funnel: BTreeMap<&'static str, usize>,
}

impl Found {
    pub fn count(&mut self, step: &'static str) {
        *self.funnel.entry(step).or_default() += 1;
    }

    pub fn rules_out(&mut self, step: &'static str, case: Case) {
        self.count(step);
        self.ruled_out.push(case);
    }

    pub fn settled(&mut self, case: Case) {
        self.count("settled");
        self.cases.push(case);
    }
}

fn first_of_each(cases: &mut Vec<Case>) {
    let mut seen = BTreeSet::new();
    cases.retain(|case| seen.insert((case.axis, case.item.clone(), case.event.clone())));
}

impl Found {
    pub fn distinct(mut self) -> Self {
        first_of_each(&mut self.cases);
        first_of_each(&mut self.ruled_out);
        self
    }
}

pub async fn under_their_items(
    persist: &PersistHandle,
    found: &mut Found,
    records: &[i64],
) -> Result<(), PersistError> {
    let named = persist.fleet().items_of_records(records).await?;
    for case in &mut found.cases {
        let item = named
            .iter()
            .find(|(record, key, _)| case.item == format!("record:{record}") && key == case.axis);
        if let Some((_, _, item)) = item {
            case.item.clone_from(item);
        }
    }
    Ok(())
}

pub fn fleet_group(run: &str) -> String {
    format!("{FLEET}{}", run.split('#').next().unwrap_or(run))
}

pub fn ask_of<Q: Serialize>(state: &Value, questions: &Q) -> Option<Value> {
    Some(json!({"state": state, "questions": questions}))
}

pub fn run_of(group: &str) -> &str {
    group.strip_prefix(FLEET).unwrap_or_default()
}

pub fn sessions_behind(case: &Case, seats: &[SeatOfRun]) -> Vec<i64> {
    if let Some(own) = case.session_id {
        return vec![own];
    }
    let run = run_of(&case.group);
    let there = |seat: &&SeatOfRun| seat.run_id == run && seat.started_at <= case.known_at;
    let there: BTreeSet<i64> = seats.iter().filter(there).map(|s| s.session_id).collect();
    there.into_iter().collect()
}

pub fn yes_or_no(is_so: bool) -> String {
    is_so.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(seconds, 0).unwrap_or_default()
    }

    fn seat(run: &str, session_id: i64, started: i64) -> SeatOfRun {
        SeatOfRun {
            run_id: run.to_owned(),
            session_id,
            started_at: at(started),
        }
    }

    fn case(session_id: Option<i64>) -> Case {
        Case {
            axis: "next_step",
            item: "receipt:1".to_owned(),
            group: fleet_group("run#gate:abc"),
            session_id,
            decided_at: at(100),
            known_at: at(200),
            features: Features::default(),
            target: "retry".to_owned(),
            incumbent: None,
            ask: None,
            event: "receipt:2".to_owned(),
        }
    }

    #[test]
    fn a_check_of_the_shared_tree_comes_from_every_seat_there_when_it_was_settled() {
        let seats = [
            seat("run", 8, 150),
            seat("run", 7, 10),
            seat("run", 9, 201),
            seat("other", 5, 10),
        ];
        assert_eq!(sessions_behind(&case(None), &seats), [7, 8]);
        assert_eq!(sessions_behind(&case(Some(3)), &seats), [3]);
        assert!(sessions_behind(&case(None), &[]).is_empty());
    }
}
