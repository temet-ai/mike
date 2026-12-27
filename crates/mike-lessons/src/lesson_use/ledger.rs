use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Utc};

use super::evidence::{LeftOutCase, Rewrite, Said, Supply};
use crate::lesson_cache::situation::call_for;
use crate::lesson_cache::{LessonSituation, UseRecord};

#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    judged: i32,
    applicable: i32,
    told: i32,
    used: i32,
}

impl Tally {
    fn counted(self) -> UseRecord {
        UseRecord {
            judged: i64::from(self.judged > 0),
            applicable: i64::from(self.applicable > 0),
            told: i64::from(self.told > 0),
            used: i64::from(self.used > 0),
        }
    }

    fn add(&mut self, other: Self) {
        self.judged += other.judged;
        self.applicable += other.applicable;
        self.told += other.told;
        self.used += other.used;
    }
}

#[derive(Debug, Default, Clone)]
struct Mean {
    sum: Vec<f64>,
    count: i32,
}

impl Mean {
    fn add(&mut self, state: &[f32], times: i32) {
        self.sum.resize(state.len(), 0.0);
        for (total, value) in self.sum.iter_mut().zip(state) {
            *total += f64::from(times) * f64::from(*value);
        }
        self.count += times;
    }

    fn join(&mut self, other: &Self) {
        self.sum.resize(self.sum.len().max(other.sum.len()), 0.0);
        for (total, value) in self.sum.iter_mut().zip(&other.sum) {
            *total += value;
        }
        self.count += other.count;
    }

    fn value(&self) -> Option<Vec<f32>> {
        (self.count > 0).then(|| {
            self.sum
                .iter()
                .map(|total| (total / f64::from(self.count)) as f32)
                .collect()
        })
    }
}

#[derive(Debug, Default, Clone)]
struct LessonSoFar {
    sessions: HashMap<i64, Tally>,
    record: UseRecord,
    applied: Mean,
    beside: Mean,
}

impl LessonSoFar {
    fn count(&mut self, session: i64, more: Tally) {
        let tally = self.sessions.entry(session).or_default();
        let before = tally.counted();
        tally.add(more);
        let after = tally.counted();
        self.record.judged += after.judged - before.judged;
        self.record.applicable += after.applicable - before.applicable;
        self.record.told += after.told - before.told;
        self.record.used += after.used - before.used;
    }

    fn change(&mut self, supply: &Supply, said: Said, times: i32) {
        self.count(
            supply.session_id,
            Tally {
                judged: times * i32::from(said.applied.is_some()),
                applicable: times * i32::from(said.applied == Some(true)),
                told: times * i32::from(said.used.is_some()),
                used: times * i32::from(said.used == Some(true)),
            },
        );
        if let (Some(state), Some(applied)) = (&supply.state, said.applied) {
            let mean = if applied {
                &mut self.applied
            } else {
                &mut self.beside
            };
            mean.add(state, times);
        }
    }

    fn join(&mut self, other: &Self) {
        for (session, tally) in &other.sessions {
            self.count(*session, *tally);
        }
        self.applied.join(&other.applied);
        self.beside.join(&other.beside);
    }

    fn situation(&self, lesson_id: i64) -> LessonSituation {
        LessonSituation {
            lesson_id,
            applied_mean: self.applied.value(),
            applied_n: self.applied.count,
            beside_mean: self.beside.value(),
            beside_n: self.beside.count,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LessonRecord {
    pub lesson_id: i64,
    pub record: UseRecord,
    pub situation: LessonSituation,
}

#[derive(Debug)]
pub struct Ledger<'a> {
    texts: HashMap<i64, LessonSoFar>,
    rewrites: &'a [Rewrite],
}

impl<'a> Ledger<'a> {
    pub fn new(rewrites: &'a [Rewrite]) -> Self {
        Self {
            texts: HashMap::new(),
            rewrites,
        }
    }

    pub fn learn(&mut self, supply: &Supply, said: Said) {
        self.text(supply).change(supply, said, 1);
    }

    pub fn forget(&mut self, supply: &Supply, said: Said) {
        self.text(supply).change(supply, said, -1);
    }

    fn text(&mut self, supply: &Supply) -> &mut LessonSoFar {
        self.texts.entry(supply.lesson_id).or_default()
    }

    fn line_of(&self, lesson_id: i64, at: DateTime<Utc>) -> BTreeSet<i64> {
        let mut line = BTreeSet::from([lesson_id]);
        let mut open = vec![lesson_id];
        while let Some(newer) = open.pop() {
            let replaced = self
                .rewrites
                .iter()
                .filter(|rewrite| rewrite.newer == newer && rewrite.since <= at)
                .map(|rewrite| rewrite.older);
            for older in replaced {
                if line.insert(older) {
                    open.push(older);
                }
            }
        }
        line
    }

    fn so_far(&self, lesson_id: i64, at: DateTime<Utc>) -> Cow<'_, LessonSoFar> {
        let line = self.line_of(lesson_id, at);
        let mut known = line.iter().filter_map(|text| self.texts.get(text));
        let mut whole = known.next().map_or_else(Cow::default, Cow::Borrowed);
        for text in known {
            whole.to_mut().join(text);
        }
        whole
    }

    pub fn once_counted(
        &self,
        left_out: &[LeftOutCase],
        (lesson_id, at): (i64, DateTime<Utc>),
    ) -> bool {
        if left_out.is_empty() {
            return false;
        }
        let line = self.line_of(lesson_id, at);
        left_out
            .iter()
            .any(|case| line.contains(&case.lesson_id) && case.since < at)
    }

    pub fn known_to(&self, supply: &Supply) -> (UseRecord, Option<f64>) {
        let so_far = self.so_far(supply.lesson_id, supply.supplied_at);
        let score = supply
            .state
            .as_deref()
            .and_then(|state| call_for(&so_far.situation(supply.lesson_id), state).score())
            .map(f64::from);
        (so_far.record, score)
    }

    pub fn records(&self, at: DateTime<Utc>) -> Vec<LessonRecord> {
        let rewritten = self.rewrites.iter().map(|rewrite| rewrite.newer);
        let lessons: BTreeSet<i64> = self.texts.keys().copied().chain(rewritten).collect();
        lessons
            .into_iter()
            .map(|lesson_id| {
                let so_far = self.so_far(lesson_id, at);
                LessonRecord {
                    lesson_id,
                    record: so_far.record,
                    situation: so_far.situation(lesson_id),
                }
            })
            .filter(|lesson| lesson.record.judged + lesson.record.told > 0)
            .collect()
    }
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod tests;
