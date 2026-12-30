use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};

use super::examples::Example;

const NEWEST_TO_TEST: f64 = 0.2;
const MOST_DAYS_TO_TEST: i64 = 14;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Parts {
    pub train: Vec<Example>,
    pub test: Vec<Example>,
    pub left_out: LeftOut,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LeftOut {
    pub family_in_the_test: usize,
}

pub fn parts(examples: &[Example], known_at: DateTime<Utc>) -> Parts {
    let test_from = test_from(examples, known_at);
    let (test, older): (Vec<Example>, Vec<Example>) = examples
        .iter()
        .cloned()
        .partition(|row| !row.only_trains && row.supplied_at >= test_from);
    let tested = families(&test);
    let before = older.len();
    let train: Vec<Example> = older
        .into_iter()
        .filter(|row| !tested.contains(&row.family_id))
        .collect();
    Parts {
        left_out: LeftOut {
            family_in_the_test: before - train.len(),
        },
        train,
        test,
    }
}

fn test_from(examples: &[Example], known_at: DateTime<Utc>) -> DateTime<Utc> {
    let mut supplied: Vec<DateTime<Utc>> = examples
        .iter()
        .filter(|row| !row.only_trains && row.said.applied.is_some())
        .map(|row| row.supplied_at)
        .collect();
    supplied.sort_unstable();
    let newest = (NEWEST_TO_TEST * supplied.len() as f64) as usize;
    let first = supplied.len() - newest;
    let earliest = known_at - Duration::days(MOST_DAYS_TO_TEST);
    supplied
        .get(first)
        .map_or(known_at, |from| (*from).max(earliest))
}

pub fn families(rows: &[Example]) -> HashSet<i64> {
    rows.iter().map(|row| row.family_id).collect()
}

#[cfg(test)]
#[path = "partition_tests.rs"]
mod tests;
