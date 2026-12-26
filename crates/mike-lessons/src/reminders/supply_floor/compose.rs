use serde_json::{Value, json};

use super::Candidate;
use super::questions::{key, situation_key};
use crate::lesson_situation::COMES_UP_AT;
use crate::llm::decisions::point::Asked;

pub const FLOOR: f64 = 0.5;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Supply {
    pub keep: Vec<i64>,
    pub hold: Vec<i64>,
    pub not_yet: Vec<i64>,
    pub no_answer: Vec<i64>,
    pub score: f64,
    pub chances: Vec<(i64, f64)>,
    pub situations: Vec<(i64, f64)>,
    pub let_through: Vec<i64>,
    pub let_through_chance: f64,
    pub no_room: Vec<i64>,
}

impl Supply {
    pub fn json(&self) -> Value {
        let mut recorded = json!({
            "score": self.score,
            "keep": self.keep,
            "hold": self.hold,
            "not_yet": self.not_yet,
            "no_answer": self.no_answer,
            "chances": self.chances,
            "situations": self.situations,
            "floor": FLOOR,
            "comes_up_at": COMES_UP_AT,
        });
        if !self.let_through.is_empty() {
            recorded["let_through"] = json!(self.let_through);
            recorded["let_through_chance"] = json!(self.let_through_chance);
        }
        if !self.no_room.is_empty() {
            recorded["no_room"] = json!(self.no_room);
        }
        recorded
    }

    pub fn applied(&self) -> &'static str {
        if self.hold.is_empty() && self.not_yet.is_empty() && self.no_answer.is_empty() {
            "sent"
        } else {
            "held"
        }
    }

    fn sort(&mut self, lesson: &Candidate<'_>, chance: f64, met: Option<f64>) {
        let place = if chance < FLOOR {
            &mut self.hold
        } else if !lesson.situational {
            &mut self.keep
        } else {
            match met {
                Some(met) if met >= COMES_UP_AT => &mut self.keep,
                Some(_) => &mut self.not_yet,
                None => &mut self.no_answer,
            }
        };
        place.push(lesson.id);
    }
}

pub fn compose(asked: &Asked, lessons: &[Candidate<'_>]) -> Option<Supply> {
    if asked.failed() {
        return None;
    }
    let mut supply = Supply {
        chances: lessons
            .iter()
            .map(|lesson| asked.noul(&key(lesson.id)).map(|p| (lesson.id, p)))
            .collect::<Option<_>>()?,
        ..Supply::default()
    };
    for (lesson, (_, chance)) in lessons.iter().zip(supply.chances.clone()) {
        let met = lesson
            .situational
            .then(|| asked.noul(&situation_key(lesson.id)))
            .flatten();
        supply.situations.extend(met.map(|p| (lesson.id, p)));
        supply.sort(lesson, chance, met);
    }
    let right: f64 = supply
        .chances
        .iter()
        .map(|(_, p)| if *p >= FLOOR { *p } else { 1.0 - *p })
        .sum();
    supply.score = right / supply.chances.len().max(1) as f64;
    Some(supply)
}
