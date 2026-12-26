use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::comparison::{Comparison, Unit, compare};
use crate::store::persistence::lessons_repo::{LessonsDb, LessonsPersist as _};
use crate::store::persistence::{PersistError, PersistHandle};

const STEP: &str = "step";
const AFTER_A_STEP: &str = "after a tool step";
const NOTE: &str = "Both groups are read the same way, from the first request after the draw, whether or not the lesson arrived. Each draw is weighed by one over the chance of its group. The interval counts sessions, not draws. An outcome that was lost is not a no. A lesson counts once in a context, with its first draw. Draws after a tool step are apart from those at prompts and in no other group.";

#[derive(Debug, Clone, Default, sqlx::FromRow)]
pub struct DrawnRow {
    pub stage: String,
    pub program: Option<bool>,
    pub session: String,
    pub chance: f64,
    pub drawn: bool,
    pub censored: Option<String>,
    pub orders: Option<bool>,
    pub bans: Option<bool>,
    pub names_moment: Option<bool>,
    pub did: Option<bool>,
    pub broke: Option<bool>,
    pub came_up: Option<bool>,
    pub did_before: Option<bool>,
    pub told: Option<bool>,
    pub delivered: Option<bool>,
    pub reached_otherwise: Option<bool>,
    pub did_later: Option<bool>,
    pub broke_later: Option<bool>,
}

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct WeekOfHolds {
    pub week: NaiveDate,
    pub stage: String,
    pub holds: i64,
    pub drawn: i64,
    pub exposed: i64,
    pub settled: i64,
    pub was_right: i64,
    pub one_sided: i64,
    pub right_rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Compared {
    pub scope: String,
    pub measure: &'static str,
    pub meaning: &'static str,
    #[serde(flatten)]
    pub comparison: Comparison,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Counted {
    pub draws: usize,
    pub not_read_yet: usize,
    pub without_an_outcome: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DrawReport {
    pub note: &'static str,
    #[serde(flatten)]
    pub at_prompts: Counted,
    pub after_a_step: Counted,
    pub comparisons: Vec<Compared>,
    pub holds_by_week: Vec<WeekOfHolds>,
}

struct Measure {
    name: &'static str,
    meaning: &'static str,
    counts: fn(&DrawnRow) -> bool,
    value: fn(&DrawnRow) -> Option<bool>,
}

impl DrawnRow {
    fn is_after_a_step(&self) -> bool {
        self.stage == STEP
    }
}

fn is_read(row: &DrawnRow) -> bool {
    row.censored.is_some() || row.did.is_some() || row.broke.is_some()
}

static MEASURES: [Measure; 7] = [
    Measure {
        name: "reached_the_session",
        meaning: "A request of the window carried these words, by this draw or by another decision.",
        counts: is_read,
        value: |row| {
            if row.delivered == Some(true) {
                return Some(true);
            }
            row.delivered.and(row.reached_otherwise)
        },
    },
    Measure {
        name: "did_it",
        meaning: "The session ran a command or tool that the lesson orders.",
        counts: |row| row.orders == Some(true),
        value: |row| row.did,
    },
    Measure {
        name: "did_it_for_the_first_time",
        meaning: "The same, only where it had not done so before and the prompt did not name it.",
        counts: |row| {
            row.orders == Some(true) && row.did_before != Some(true) && row.told != Some(true)
        },
        value: |row| row.did,
    },
    Measure {
        name: "broke_it",
        meaning: "The session ran a command or tool that the lesson bans.",
        counts: |row| row.bans == Some(true),
        value: |row| row.broke,
    },
    Measure {
        name: "came_up",
        meaning: "What the lesson is about came up.",
        counts: |row| row.names_moment == Some(true),
        value: |row| row.came_up,
    },
    Measure {
        name: "did_it_later",
        meaning: "It ran what the lesson orders after the window, before its context ended.",
        counts: |row| row.orders == Some(true),
        value: |row| row.did_later,
    },
    Measure {
        name: "broke_it_later",
        meaning: "It ran what the lesson bans after the window, before its context ended.",
        counts: |row| row.bans == Some(true),
        value: |row| row.broke_later,
    },
];

fn scopes(row: &DrawnRow) -> Vec<String> {
    let asker = row.program.map(|program| {
        if program {
            "asked by a program"
        } else {
            "asked by a person"
        }
    });
    if row.is_after_a_step() {
        let of_asker = asker.map(|asker| format!("{AFTER_A_STEP}, {asker}"));
        return std::iter::once(AFTER_A_STEP.to_owned())
            .chain(of_asker)
            .collect();
    }
    ["all".to_owned(), format!("drawn by {}", row.stage)]
        .into_iter()
        .chain(asker.map(str::to_owned))
        .collect()
}

pub fn comparisons(rows: &[DrawnRow]) -> Vec<Compared> {
    let named: Vec<(Vec<String>, &DrawnRow)> = rows.iter().map(|row| (scopes(row), row)).collect();
    let every: BTreeSet<&String> = named.iter().flat_map(|(scopes, _)| scopes).collect();
    every
        .into_iter()
        .flat_map(|scope| {
            let within: Vec<&DrawnRow> = named
                .iter()
                .filter(|(scopes, _)| scopes.contains(scope))
                .map(|(_, row)| *row)
                .collect();
            MEASURES
                .iter()
                .filter_map(move |measure| compared(scope, measure, &within))
        })
        .collect()
}

fn compared(scope: &str, measure: &Measure, rows: &[&DrawnRow]) -> Option<Compared> {
    let units: Vec<Unit> = rows
        .iter()
        .filter(|row| (measure.counts)(row))
        .map(|row| Unit {
            session: row.session.clone(),
            chance: row.chance,
            drawn: row.drawn,
            value: (measure.value)(row),
        })
        .collect();
    (!units.is_empty()).then(|| Compared {
        scope: scope.to_owned(),
        measure: measure.name,
        meaning: measure.meaning,
        comparison: compare(&units),
    })
}

fn counted(rows: &[DrawnRow], after_a_step: bool) -> Counted {
    let mut counted = Counted::default();
    let here = rows
        .iter()
        .filter(|row| row.is_after_a_step() == after_a_step);
    for row in here {
        counted.draws += 1;
        counted.not_read_yet += usize::from(!is_read(row));
        if let Some(why) = &row.censored {
            *counted.without_an_outcome.entry(why.clone()).or_default() += 1;
        }
    }
    counted
}

pub async fn draw_report(
    persist: &PersistHandle,
    since: DateTime<Utc>,
) -> Result<DrawReport, PersistError> {
    let rows = persist.lessons().drawn_rows(since).await?;
    Ok(DrawReport {
        note: NOTE,
        at_prompts: counted(&rows, false),
        after_a_step: counted(&rows, true),
        comparisons: comparisons(&rows),
        holds_by_week: persist.lessons().holds_by_week(since).await?,
    })
}

impl LessonsDb<'_> {
    async fn drawn_rows(self, since: DateTime<Utc>) -> Result<Vec<DrawnRow>, PersistError> {
        crate::metrics::time_db("lesson_draw_units", async move {
            Ok(sqlx::query_as(include_str!("draw_units.sql"))
                .bind(since)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    async fn holds_by_week(self, since: DateTime<Utc>) -> Result<Vec<WeekOfHolds>, PersistError> {
        crate::metrics::time_db("lesson_holds_by_week", async move {
            Ok(sqlx::query_as(include_str!("holds_by_week.sql"))
                .bind(since)
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "draw_report_tests.rs"]
mod tests;
