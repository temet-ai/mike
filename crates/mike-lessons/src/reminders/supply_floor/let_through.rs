use std::collections::HashSet;

use sha2::{Digest, Sha256};

use super::Candidate;
use super::compose::Supply;
use crate::lesson_delivery::worked_example::WorkedExample;
use crate::lesson_situation::COMES_UP_AT;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Share {
    chance: f64,
    any_situation: bool,
}

impl Share {
    pub fn percent(percent: i64) -> Self {
        Self {
            chance: percent.clamp(0, 100) as f64 / 100.0,
            any_situation: false,
        }
    }

    #[cfg(test)]
    pub fn of(chance: f64) -> Self {
        Self {
            chance,
            any_situation: false,
        }
    }

    #[must_use]
    pub fn in_any_situation(self) -> Self {
        Self {
            any_situation: true,
            ..self
        }
    }

    pub fn chance(self) -> f64 {
        self.chance
    }

    pub fn admits_at_a_step(self, situational: bool) -> bool {
        self.chance > 0.0 && self.chance < 1.0 && (self.any_situation || !situational)
    }

    pub fn eligible(self, supply: &Supply, lessons: &[Candidate<'_>]) -> Vec<i64> {
        if self.chance <= 0.0 || supply.hold.is_empty() {
            return Vec::new();
        }
        let held: HashSet<_> = supply.hold.iter().copied().collect();
        lessons
            .iter()
            .filter(|lesson| held.contains(&lesson.id))
            .filter(|lesson| !lesson.topic_line)
            .filter(|lesson| WorkedExample::read(lesson.text).is_none())
            .filter(|lesson| {
                self.any_situation || !lesson.situational || came_up(supply, lesson.id)
            })
            .map(|lesson| lesson.id)
            .collect()
    }

    pub fn picks(
        self,
        (session, context_id): (&str, i64),
        supply: &Supply,
        lessons: &[Candidate<'_>],
    ) -> Vec<i64> {
        let mut eligible = self.eligible(supply, lessons);
        eligible.retain(|id| draw(session, context_id, *id) < self.chance);
        eligible
    }
}

fn came_up(supply: &Supply, lesson_id: i64) -> bool {
    supply
        .situations
        .iter()
        .any(|(id, met)| *id == lesson_id && *met >= COMES_UP_AT)
}

pub(crate) fn draw(session: &str, context_id: i64, lesson_id: i64) -> f64 {
    dice(&format!("{session}:{context_id}:{lesson_id}"))
}

pub(crate) fn draw_at_a_step(session: &str, context_id: i64, lesson_id: i64) -> f64 {
    dice(&format!("step:{session}:{context_id}:{lesson_id}"))
}

pub(crate) fn dice(thrown_for: &str) -> f64 {
    let digest = Sha256::digest(thrown_for.as_bytes());
    let head = digest
        .iter()
        .take(4)
        .fold(0_u32, |so_far, byte| (so_far << 8) | u32::from(*byte));
    f64::from(head) / (f64::from(u32::MAX) + 1.0)
}

#[cfg(test)]
#[path = "let_through_tests.rs"]
mod tests;
