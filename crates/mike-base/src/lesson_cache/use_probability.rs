use serde::{Deserialize, Serialize};

pub const INPUTS: usize = 7;
const USUAL_FAN: f64 = 4.0;
const LOWEST_SCORE: f64 = 0.05;
pub(super) const SEMANTIC_FLOOR: f32 = 0.40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UseRecord {
    pub judged: i64,
    pub applicable: i64,
    pub used: i64,
}

impl UseRecord {
    fn used_odds(self) -> f64 {
        odds(self.used, self.applicable - self.used)
    }

    fn applicable_odds(self) -> f64 {
        odds(self.applicable, self.judged - self.applicable)
    }

    pub(super) fn match_weight(self) -> f64 {
        2.0 * (self.used as f64 + 1.0) / (self.applicable as f64 + 2.0)
    }
}

pub fn too_low_for_a_vector(score: f64, record: UseRecord) -> bool {
    score / record.match_weight() < f64::from(SEMANTIC_FLOOR)
}

fn odds(for_it: i64, against: i64) -> f64 {
    ((for_it.max(0) as f64 + 1.0) / (against.max(0) as f64 + 1.0)).ln()
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UseInputs {
    pub score: f64,
    pub record: UseRecord,
    pub fan: Option<u32>,
    pub situation: Option<f64>,
    pub by_words: bool,
}

impl UseInputs {
    pub fn values(&self) -> [f64; INPUTS] {
        [
            1.0,
            self.score.max(LOWEST_SCORE).ln(),
            self.record.used_odds(),
            self.record.applicable_odds(),
            self.fan.map_or(USUAL_FAN, |fan| f64::from(fan.max(1))).ln(),
            self.situation.unwrap_or(0.0),
            f64::from(u8::from(self.by_words)),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UseWeights {
    pub base: f64,
    pub score: f64,
    pub used_odds: f64,
    pub applicable_odds: f64,
    pub fan: f64,
    pub situation: f64,
    pub by_words: f64,
}

impl UseWeights {
    pub const BUILT_IN: Self = Self {
        base: -0.9,
        score: 0.7,
        used_odds: 0.15,
        applicable_odds: 0.15,
        fan: -0.15,
        situation: 1.5,
        by_words: 0.4,
    };

    pub fn to_array(self) -> [f64; INPUTS] {
        [
            self.base,
            self.score,
            self.used_odds,
            self.applicable_odds,
            self.fan,
            self.situation,
            self.by_words,
        ]
    }

    pub fn from_array(values: [f64; INPUTS]) -> Self {
        let [
            base,
            score,
            used_odds,
            applicable_odds,
            fan,
            situation,
            by_words,
        ] = values;
        Self {
            base,
            score,
            used_odds,
            applicable_odds,
            fan,
            situation,
            by_words,
        }
    }

    pub fn probability(&self, inputs: &UseInputs) -> f64 {
        let sum: f64 = self
            .to_array()
            .iter()
            .zip(inputs.values())
            .map(|(weight, value)| weight * value)
            .sum();
        1.0 / (1.0 + (-sum).exp())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UseCalibration {
    pub id: Option<i64>,
    pub weights: UseWeights,
    pub floor: f64,
}

impl UseCalibration {
    pub const BUILT_IN: Self = Self {
        id: None,
        weights: UseWeights::BUILT_IN,
        floor: 0.085,
    };

    pub fn estimate(&self, inputs: &UseInputs) -> UseEstimate {
        UseEstimate {
            probability: self.weights.probability(inputs),
            fan: inputs.fan.unwrap_or_default(),
            by_words: inputs.by_words,
            calibration: self.id,
        }
    }

    pub fn passes(&self, estimate: &UseEstimate) -> bool {
        estimate.probability >= self.floor
    }
}

impl Default for UseCalibration {
    fn default() -> Self {
        Self::BUILT_IN
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UseEstimate {
    pub probability: f64,
    pub fan: u32,
    #[serde(default)]
    pub by_words: bool,
    pub calibration: Option<i64>,
}
