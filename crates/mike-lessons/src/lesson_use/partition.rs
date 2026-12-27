use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};

use super::cuts::{
    APPLIED, APPLIED_FAMILIES_TO_CHOOSE, APPLIED_FAMILIES_TO_PROVE, Is, USED,
    USED_FAMILIES_TO_PROVE,
};
use super::examples::Example;

const SHARE_LEFT_TO_TRAIN: f64 = 0.4;
const MOST_WEEKS: i64 = 26;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parts {
    pub train: Vec<Example>,
    pub calibration: Vec<Example>,
    pub test: Vec<Example>,
    pub left_out: LeftOut,
    pub test_from: DateTime<Utc>,
    pub calibration_from: DateTime<Utc>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LeftOut {
    pub family_in_a_later_part: usize,
    pub known_too_late: usize,
    pub too_new_to_train: usize,
}

pub fn parts(examples: &[Example], known_at: DateTime<Utc>) -> Parts {
    let (past, measured): (Vec<Example>, Vec<Example>) =
        examples.iter().cloned().partition(|row| row.only_trains);
    let mut parts = parts_in_time(&measured, known_at);
    parts.train_on(past);
    parts
}

impl Parts {
    fn train_on(&mut self, past: Vec<Example>) {
        let until = self.calibration_from;
        let (older, newer): (Vec<Example>, Vec<Example>) =
            past.into_iter().partition(|row| row.supplied_at < until);
        let mut later = families(&self.test);
        later.extend(families(&self.calibration));
        self.left_out.too_new_to_train += newer.len();
        self.train
            .extend(known_before(older, until, &later, &mut self.left_out));
        self.train.sort_by_key(|row| (row.supplied_at, row.item_id));
    }
}

fn parts_in_time(examples: &[Example], known_at: DateTime<Utc>) -> Parts {
    let to_prove = [
        (APPLIED, APPLIED_FAMILIES_TO_PROVE),
        (USED, USED_FAMILIES_TO_PROVE),
    ];
    let test_from = whole_weeks_before(examples, known_at, &to_prove);
    let before: Vec<Example> = examples
        .iter()
        .filter(|row| row.supplied_at < test_from)
        .cloned()
        .collect();
    let calibration_from =
        whole_weeks_before(&before, test_from, &[(APPLIED, APPLIED_FAMILIES_TO_CHOOSE)]);
    let test: Vec<Example> = examples
        .iter()
        .filter(|row| row.supplied_at >= test_from)
        .cloned()
        .collect();
    let (older, middle): (Vec<Example>, Vec<Example>) = before
        .into_iter()
        .partition(|row| row.supplied_at < calibration_from);
    let mut left_out = LeftOut::default();
    let mut later = families(&test);
    let calibration = known_before(middle, test_from, &later, &mut left_out);
    later.extend(families(&calibration));
    let train = known_before(older, calibration_from, &later, &mut left_out);
    Parts {
        train,
        calibration,
        test,
        left_out,
        test_from,
        calibration_from,
    }
}

fn families_with(rows: &[&Example], is: Is) -> usize {
    let found = rows.iter().filter(|row| is(row));
    found.map(|row| row.family_id).collect::<HashSet<_>>().len()
}

fn whole_weeks_before(
    examples: &[Example],
    end: DateTime<Utc>,
    wanted: &[(Is, usize)],
) -> DateTime<Utc> {
    let all: Vec<&Example> = examples.iter().collect();
    let has_enough =
        |rows: &[&Example], (is, least): &(Is, usize)| families_with(rows, *is) >= *least;
    let (first, others) = wanted.split_at(1.min(wanted.len()));
    let reachable = others.iter().filter(|want| has_enough(&all, want));
    let wanted: Vec<&(Is, usize)> = first.iter().chain(reachable).collect();
    let least_left = (SHARE_LEFT_TO_TRAIN * examples.len() as f64) as usize;
    let mut from = end - Duration::days(7);
    for weeks in 1..=MOST_WEEKS {
        let start = end - Duration::days(7 * weeks);
        let (newer, older): (Vec<&Example>, Vec<&Example>) =
            all.iter().partition(|row| row.supplied_at >= start);
        if weeks > 1 && older.len() < least_left {
            break;
        }
        from = start;
        if wanted.iter().all(|want| has_enough(&newer, want)) {
            break;
        }
    }
    from
}

fn known_before(
    rows: Vec<Example>,
    cutoff: DateTime<Utc>,
    later: &HashSet<i64>,
    left_out: &mut LeftOut,
) -> Vec<Example> {
    rows.into_iter()
        .filter(|row| {
            let shared = later.contains(&row.family_id);
            let late = !shared && row.available_at > cutoff;
            left_out.family_in_a_later_part += usize::from(shared);
            left_out.known_too_late += usize::from(late);
            !shared && !late
        })
        .collect()
}

pub fn families(rows: &[Example]) -> HashSet<i64> {
    rows.iter().map(|row| row.family_id).collect()
}

#[cfg(test)]
#[path = "partition_tests.rs"]
mod tests;
