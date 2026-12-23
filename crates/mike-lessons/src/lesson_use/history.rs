use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;

use crate::lesson_cache::{UseInputs, UseRecord, too_low_for_a_vector};

const VERDICT_LAG_HOURS: i64 = 2;
const NOT_APPLICABLE: &str = "not_applicable";
const USED: &str = "used";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JudgedSupply {
    pub lesson_id: i64,
    pub session_id: i64,
    pub supplied_at: DateTime<Utc>,
    pub chosen: bool,
    pub score: Option<f64>,
    pub situation_score: Option<f64>,
    pub fan: Option<i32>,
    pub by_words: Option<bool>,
    pub verdict: String,
    pub by_jev: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Labelled {
    pub supplied_at: DateTime<Utc>,
    pub inputs: UseInputs,
    pub used: bool,
    pub applicable: bool,
    pub by_jev: bool,
}

#[derive(Debug, Default)]
struct RecordSoFar {
    sessions: HashMap<i64, (bool, bool)>,
    counts: UseRecord,
}

impl RecordSoFar {
    fn learn(&mut self, row: &JudgedSupply) {
        let known = self.sessions.entry(row.session_id).or_insert_with(|| {
            self.counts.judged += 1;
            (false, false)
        });
        if !known.0 && row.verdict != NOT_APPLICABLE {
            known.0 = true;
            self.counts.applicable += 1;
        }
        if !known.1 && row.verdict == USED {
            known.1 = true;
            self.counts.used += 1;
        }
    }
}

pub fn labelled(judged: &[JudgedSupply]) -> Vec<Labelled> {
    let mut by_lesson: HashMap<i64, Vec<&JudgedSupply>> = HashMap::new();
    for row in judged {
        by_lesson.entry(row.lesson_id).or_default().push(row);
    }
    let mut rows: Vec<(i64, Labelled)> = by_lesson
        .into_iter()
        .flat_map(|(lesson, supplies)| {
            of_lesson(supplies)
                .into_iter()
                .map(move |row| (lesson, row))
        })
        .collect();
    rows.sort_by_key(|(lesson, row)| (row.supplied_at, *lesson));
    rows.into_iter().map(|(_, row)| row).collect()
}

fn of_lesson(mut supplies: Vec<&JudgedSupply>) -> Vec<Labelled> {
    supplies.sort_by_key(|row| row.supplied_at);
    let mut so_far = RecordSoFar::default();
    let mut waiting = supplies.iter().peekable();
    let mut rows = Vec::new();
    for row in &supplies {
        let judged_by_now = row.supplied_at - Duration::hours(VERDICT_LAG_HOURS);
        while let Some(earlier) = waiting.next_if(|earlier| earlier.supplied_at <= judged_by_now) {
            so_far.learn(earlier);
        }
        let Some(score) = row.score.filter(|_| row.chosen) else {
            continue;
        };
        rows.push(Labelled {
            supplied_at: row.supplied_at,
            inputs: UseInputs {
                score,
                record: so_far.counts,
                fan: row.fan.and_then(|fan| u32::try_from(fan).ok()),
                situation: row.situation_score,
                by_words: row
                    .by_words
                    .unwrap_or_else(|| too_low_for_a_vector(score, so_far.counts)),
            },
            used: row.verdict == USED,
            applicable: row.verdict != NOT_APPLICABLE,
            by_jev: row.by_jev,
        });
    }
    rows
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
