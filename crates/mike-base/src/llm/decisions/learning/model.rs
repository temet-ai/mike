use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::case::{Inputs, Named};
use super::cutoffs::Cutoffs;

pub const FORMAT: i32 = 1;
const SIGNIFICANT_DIGITS: usize = 9;
const NOTHING: f64 = 1e-12;

pub type Chances = BTreeMap<String, f64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    YesNo,
    Fixed,
    Ranked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Input {
    pub name: String,
    pub always: bool,
    pub low: f64,
    pub high: f64,
    pub spread: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub kind: Kind,
    pub inputs: Vec<Input>,
    pub answers: Vec<String>,
    pub weights: Vec<Vec<f64>>,
    pub base: Vec<f64>,
    pub temperature: f64,
    pub decides_from: f64,
    pub cutoffs: Cutoffs,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub answer: String,
    pub confidence: f64,
    pub chances: Chances,
}

pub fn rounded(value: f64) -> f64 {
    if value.abs() < NOTHING {
        return 0.0;
    }
    format!("{value:.SIGNIFICANT_DIGITS$e}")
        .parse()
        .unwrap_or(value)
}

impl Input {
    pub fn scaled(&self, named: &Named) -> f64 {
        let value = named.get(&self.name).copied().unwrap_or(0.0);
        value.clamp(self.low, self.high) / self.spread
    }
}

pub(super) struct TargetScores {
    scores: Vec<f64>,
    highest: f64,
    target: f64,
}

impl TargetScores {
    pub(super) fn chance(&self, temperature: f64) -> f64 {
        let highest = self.highest / temperature;
        if !highest.is_finite() {
            return 0.0;
        }
        let weight = |score: f64| (score / temperature - highest).exp();
        let whole: f64 = self.scores.iter().copied().map(weight).sum();
        weight(self.target) / whole
    }
}

impl Model {
    pub(super) fn calibration_scores(&self, inputs: &Inputs, target: &str) -> Option<TargetScores> {
        debug_assert_eq!(self.temperature, 1.0);
        let scores = self.scores(inputs)?;
        let target = scores.iter().rev().find(|(name, _)| name == target)?.1;
        let scores: Vec<f64> = scores.into_iter().map(|(_, score)| score).collect();
        let highest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Some(TargetScores {
            scores,
            highest,
            target,
        })
    }

    pub fn digest(&self) -> String {
        let written = serde_json::to_string(self).unwrap_or_default();
        hex::encode(Sha256::digest(format!("{FORMAT}:{written}")))
    }

    pub fn rounded(mut self) -> Self {
        for input in &mut self.inputs {
            input.low = rounded(input.low);
            input.high = rounded(input.high);
            input.spread = rounded(input.spread);
        }
        for weight in self.weights.iter_mut().flatten().chain(&mut self.base) {
            *weight = rounded(*weight);
        }
        self.temperature = rounded(self.temperature);
        self.decides_from = rounded(self.decides_from);
        self
    }

    pub fn fault(&self) -> Option<&'static str> {
        let rows = match self.kind {
            Kind::YesNo | Kind::Ranked => 1,
            Kind::Fixed => self.answers.len(),
        };
        let numbers = self.weights.iter().flatten().chain(&self.base);
        if self.weights.len() != rows || self.base.len() != rows || rows == 0 {
            Some("the number of weight rows does not fit the answers")
        } else if self
            .weights
            .iter()
            .any(|row| row.len() != self.inputs.len())
        {
            Some("the number of weights does not fit the inputs")
        } else if !numbers.clone().all(|number| number.is_finite()) {
            Some("a weight is not a number")
        } else if !(self.temperature.is_finite() && self.temperature > 0.0) {
            Some("the temperature is not above 0")
        } else if self.inputs.iter().any(|input| {
            !(input.spread.is_finite() && input.spread > 0.0 && input.low <= input.high)
        }) {
            Some("an input has no usable range")
        } else {
            self.cutoffs.fault()
        }
    }

    fn reads(&self, named: &Named) -> bool {
        let has = |input: &Input| named.contains_key(&input.name);
        self.inputs.iter().any(has) && self.inputs.iter().all(|input| !input.always || has(input))
    }

    fn score(&self, row: usize, named: &Named) -> f64 {
        let weighed: f64 = self
            .inputs
            .iter()
            .zip(&self.weights[row])
            .map(|(input, weight)| input.scaled(named) * weight)
            .sum();
        (weighed + self.base[row]) / self.temperature
    }

    fn scores(&self, inputs: &Inputs) -> Option<Vec<(String, f64)>> {
        match (self.kind, inputs) {
            (Kind::YesNo, Inputs::Plain(named)) => self.reads(named).then(|| {
                vec![
                    ("false".to_owned(), 0.0),
                    ("true".to_owned(), self.score(0, named)),
                ]
            }),
            (Kind::Fixed, Inputs::Plain(named)) => self.reads(named).then(|| {
                let answers = self.answers.iter().enumerate();
                answers
                    .map(|(row, answer)| (answer.clone(), self.score(row, named)))
                    .collect()
            }),
            (Kind::Ranked, Inputs::PerOption(options)) => {
                options.values().all(|named| self.reads(named)).then(|| {
                    options
                        .iter()
                        .map(|(option, named)| (option.clone(), self.score(0, named)))
                        .collect()
                })
            }
            _ => None,
        }
    }

    pub fn tell(&self, inputs: &Inputs) -> Option<Told> {
        let scores = self.scores(inputs)?;
        let chances = shares(&scores)?;
        let (answer, confidence) = chances.iter().fold(
            None,
            |best: Option<(&String, f64)>, (answer, chance)| match best {
                Some((_, high)) if high >= *chance => best,
                _ => Some((answer, *chance)),
            },
        )?;
        Some(Told {
            answer: answer.clone(),
            confidence,
            chances,
        })
    }

    pub fn decides(&self, told: &Told) -> bool {
        told.confidence >= self.decides_from && self.reaches_the_caller(told)
    }

    pub fn reaches_the_caller(&self, told: &Told) -> bool {
        self.cutoffs.lets_through(&told.answer, told.confidence)
    }
}

pub fn shares(scores: &[(String, f64)]) -> Option<Chances> {
    let highest = scores
        .iter()
        .map(|(_, score)| *score)
        .fold(f64::NEG_INFINITY, f64::max);
    if !highest.is_finite() {
        return None;
    }
    let whole: f64 = scores
        .iter()
        .map(|(_, score)| (score - highest).exp())
        .sum();
    Some(
        scores
            .iter()
            .map(|(answer, score)| (answer.clone(), (score - highest).exp() / whole))
            .collect(),
    )
}
