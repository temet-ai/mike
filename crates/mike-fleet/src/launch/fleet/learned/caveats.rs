use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::Value;

use super::composers::stored;
use super::example::{Case, Found, ask_of, fleet_group, yes_or_no};
use super::features::text;
use super::leaf;
use super::leaf_checks::{Judged, Pick, judged, met};
use crate::launch::fleet::leaves::judge_jev::{QUESTION_SET, questions};
use crate::launch::fleet::leaves::judge_trace::part_answer;
use crate::store::persistence::fleet::judged_reports::ReportRow;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub const SOURCE: &str = "leaf_caveat_named_v1";
pub const AXIS: &str = "caveat_*";

static IDS_FIRST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^\W*([A-Z]+\d+[a-z]?(?:\s*(?:,|/|&|and)\s*[A-Z]+\d+[a-z]?)*)\b").ok()
});
static AN_ID: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"([A-Z]+)\d+[a-z]?").ok());
static A_RANGE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^\s*(?:-|–|—|to|through|\.\.)\s*[A-Z]*\d").ok());
static NOT_ASKED_FOR: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:not (?:required|needed|asked|part)|does(?: not|n't) (?:require|need|ask)",
        r"|(?:is|are) met|holds|pass(?:es|ed)|allow(?:ed|s)|out of scope|by design|as agreed|estimate)\b",
    ))
    .ok()
});

#[derive(Debug, Clone, PartialEq, Eq)]
struct Item {
    names: BTreeSet<String>,
    is_waved_off: bool,
}

fn ids_in(words: &str) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let mut ids = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for found in AN_ID.as_ref()?.captures_iter(words) {
        ids.insert(found.get(0)?.as_str().to_owned());
        kinds.insert(found.get(1)?.as_str().to_owned());
    }
    Some((ids, kinds))
}

fn item_of(words: &str, kinds_judged: &BTreeSet<String>) -> Option<Item> {
    let first = IDS_FIRST.as_ref()?.captures(words)?.get(1)?;
    if A_RANGE.as_ref()?.is_match(&words[first.end()..]) {
        return None;
    }
    let (names, kinds) = ids_in(first.as_str())?;
    kinds.is_subset(kinds_judged).then(|| Item {
        names,
        is_waved_off: NOT_ASKED_FOR.as_ref().is_none_or(|re| re.is_match(words)),
    })
}

fn stated(judged: &Judged, id: &str) -> Result<bool, &'static str> {
    let ids: Vec<&str> = judged.criteria.iter().map(|one| one.id.as_str()).collect();
    let (_, kinds) = ids_in(&ids.join(" ")).ok_or("open: the criteria have no ids")?;
    let items: Vec<Option<Item>> = judged
        .report
        .unestablished
        .iter()
        .map(|words| item_of(words, &kinds))
        .collect();
    let of_this = || {
        items
            .iter()
            .flatten()
            .filter(|item| item.names.contains(id))
    };
    if of_this().any(|item| !item.is_waved_off) {
        Ok(true)
    } else if of_this().next().is_some() {
        Err("open: the worker calls the item no part of the criterion")
    } else if items.iter().any(Option::is_none) {
        Err("open: an item does not start with the criterion it is about")
    } else {
        Ok(false)
    }
}

fn revision(row: &ReportRow) -> (&str, &str, &str) {
    let commit = row
        .state
        .get("report")
        .map_or("", |report| text(report, "commit"));
    (row.run_id.as_str(), text(&row.state, "task"), commit)
}

fn says_the_same(row: &ReportRow, id: &str, is_named: bool) -> bool {
    let Some(judged) = judged(&row.state) else {
        return true;
    };
    let is_judged_there = judged.criteria.iter().any(|one| one.id == id);
    !is_judged_there || (stated(&judged, id) == Ok(is_named))
}

fn ruled(
    row: &ReportRow,
    (judged, place): (&Judged, usize),
    later: &[&ReportRow],
) -> Result<bool, &'static str> {
    let criterion = &judged.criteria[place];
    let is_named = stated(judged, &criterion.id)?;
    if !later
        .iter()
        .all(|later| says_the_same(later, &criterion.id, is_named))
    {
        return Err("open: a later report on the same commit says otherwise");
    }
    let is_shown = met(&criterion.check, &row.later.0, Pick::FirstAfter);
    if is_named && is_shown.is_some_and(|(is_met, _, _)| is_met) {
        return Err("open: the named check shows the criterion is met all the same");
    }
    Ok(is_named)
}

fn case(row: &ReportRow, (judged, place): (&Judged, usize), is_named: bool) -> Option<Case> {
    let key = format!("caveat_{}", place + 1);
    let (_, question) = questions(&judged.criteria, &judged.report).remove_entry(&key)?;
    let answers = row.answers.as_ref().filter(|_| row.variant == QUESTION_SET);
    Some(Case {
        axis: AXIS,
        item: format!("note:{}/{}", row.note_uuid, judged.criteria[place].id),
        group: fleet_group(&row.run_id),
        session_id: None,
        decided_at: row.decided_at,
        known_at: row.decided_at,
        features: leaf::features(&row.state, &key)?,
        target: yes_or_no(is_named),
        incumbent: answers
            .and_then(|answers| part_answer(&stored(answers), &key))
            .map(yes_or_no),
        ask: ask_of(&row.state, &BTreeMap::from([(key, question)])),
        event: format!("note:{}", row.note_uuid),
    })
}

fn after<'a>(rows: &'a [ReportRow], row: &ReportRow) -> Vec<&'a ReportRow> {
    rows.iter()
        .filter(|other| other.decided_at > row.decided_at && other.note_uuid != row.note_uuid)
        .filter(|other| revision(other) == revision(row))
        .collect()
}

pub fn read(rows: &[ReportRow]) -> Found {
    let mut found = Found::default();
    for row in rows {
        let judged = judged(&row.state);
        let Some(judged) = judged.filter(|judged| !judged.report.unestablished.is_empty()) else {
            continue;
        };
        let later = after(rows, row);
        for place in 0..judged.criteria.len() {
            found.count("criteria of a report with something unproven");
            let settled = ruled(row, (&judged, place), &later).and_then(|is_named| {
                case(row, (&judged, place), is_named).ok_or("left out: the facts were not kept")
            });
            match settled {
                Ok(case) => found.settled(case),
                Err(why) => found.count(why),
            }
        }
    }
    found
}

pub async fn find(persist: &PersistHandle, since: DateTime<Utc>) -> Result<Found, PersistError> {
    Ok(read(&persist.fleet().judged_reports_since(since).await?))
}

#[cfg(test)]
mod tests {
    use chrono::Duration;
    use serde_json::json;
    use sqlx::types::Json;
    use uuid::Uuid;

    use super::*;
    use crate::store::persistence::fleet::judged_reports::LaterCheck;

    fn report(note: u128, minutes: i64, commit: &str, unproven: &[&str]) -> ReportRow {
        ReportRow {
            note_uuid: Uuid::from_u128(note),
            run_id: "run".into(),
            decided_at: DateTime::UNIX_EPOCH + Duration::minutes(minutes),
            variant: QUESTION_SET.into(),
            state: json!({
                "task": "T1",
                "criteria": [
                    {"id": "C1", "text": "it reads commas", "check": "make read"},
                    {"id": "C2", "text": "it writes commas", "check": "A person reads it."},
                ],
                "report": {
                    "commit": commit, "criteria": ["C1", "C2"], "exercised_command": "make test",
                    "exercised_exit": 0, "exercised_output_ref": "", "tests_changed": [],
                    "unestablished": unproven,
                },
            }),
            answers: Some(json!({"caveat_1": {"type": "noul", "noul": 0.2}})),
            later: Json(Vec::new()),
        }
    }

    fn labels(rows: &[ReportRow]) -> Vec<(String, String)> {
        let cases = read(rows).cases.into_iter();
        cases
            .map(|case| {
                let id = case.item.rsplit('/').next().unwrap_or_default().to_owned();
                (id, case.target)
            })
            .collect()
    }

    fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
        let owned = |(id, target): &(&str, &str)| ((*id).to_owned(), (*target).to_owned());
        all.iter().map(owned).collect()
    }

    #[test]
    fn the_worker_who_puts_the_id_first_says_what_the_item_is_about() {
        let one = report(
            1,
            1,
            "abc",
            &["C1: a quoted comma was not tried on the live file"],
        );
        assert_eq!(
            labels(std::slice::from_ref(&one)),
            pairs(&[("C1", "true"), ("C2", "false")])
        );
        let found = read(&[one]);
        assert_eq!(found.cases[0].incumbent.as_deref(), Some("false"));
        assert_eq!(found.cases[1].incumbent, None);
        let ask = found.cases[0].ask.clone().unwrap_or_default();
        let asked: Vec<&String> = ask["questions"]
            .as_object()
            .into_iter()
            .flat_map(serde_json::Map::keys)
            .collect();
        assert_eq!(asked, ["caveat_1"]);
        assert_eq!(found.cases[0].group, "fleet:run");
    }

    #[test]
    fn an_item_that_leaves_open_what_it_is_about_rules_nothing_out() {
        for open in [
            "The live file was not tried",
            "Nothing was tried on C1",
            "C1-C2: neither was tried",
            "C1 to C2 were not tried",
            "T3: the page is not wired yet",
        ] {
            assert!(labels(&[report(1, 1, "abc", &[open])]).is_empty(), "{open}");
        }
        let both = report(1, 1, "abc", &["C1, C2: not tried on the live file"]);
        assert_eq!(labels(&[both]), pairs(&[("C1", "true"), ("C2", "true")]));
    }

    #[test]
    fn an_item_the_worker_calls_no_part_of_the_criterion_settles_only_the_others() {
        let waved_off = report(
            1,
            1,
            "abc",
            &["C1: a live run, which the check does not ask for"],
        );
        assert_eq!(labels(&[waved_off]), pairs(&[("C2", "false")]));
    }

    #[test]
    fn a_later_report_on_the_same_commit_takes_a_label_back() {
        let first = report(1, 1, "abc", &["C1: not tried on the live file"]);
        let withdrawn = report(2, 5, "abc", &["C2: not tried on the live file"]);
        let kept = pairs(&[("C1", "false"), ("C2", "true")]);
        assert_eq!(labels(&[first.clone(), withdrawn]), kept);
        let nothing_left = report(2, 5, "abc", &[]);
        assert!(!labels(&[first.clone(), nothing_left]).contains(&("C1".into(), "true".into())));
        let on_another_commit = report(2, 5, "def", &["C2: not tried on the live file"]);
        assert_eq!(labels(&[first, on_another_commit]).len(), 4);
    }

    #[test]
    fn a_green_run_of_the_named_check_outweighs_the_item() {
        let mut shown = report(1, 1, "abc", &["C1: not tried on the live file"]);
        shown.later.0.push(LaterCheck {
            receipt: 5,
            command: "make read".into(),
            exit: 0,
            at: DateTime::UNIX_EPOCH + Duration::hours(1),
        });
        assert_eq!(labels(&[shown]), pairs(&[("C2", "false")]));
    }
}
