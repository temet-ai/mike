use std::collections::{BTreeMap, BTreeSet};

use super::case::{Case, Inputs, Named};
use super::cutoffs::Cutoffs;
use super::descent::lowest;
use super::model::{Input, Kind, Model, scaled_inputs};

pub(super) const PULLS: [f64; 6] = [0.3, 1.0, 3.0, 10.0, 30.0, 100.0];
const PULL_ON_BASE: f64 = 0.01;
const FLAT: f64 = 1e-9;
const SEEN_AT_LEAST: usize = 5;
const TEMPERATURES: std::ops::RangeInclusive<i32> = -10..=20;
const SURE: f64 = 1e-9;
pub const NEVER: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub model: Model,
    pub pull: f64,
    pub calibration_log_loss: f64,
}

struct Row {
    weight: f64,
    options: Vec<Vec<(usize, f64)>>,
    right: usize,
}

pub fn log_loss(model: &Model, cases: &[&Case]) -> f64 {
    let sum: f64 = cases
        .iter()
        .map(|case| {
            let chance = model
                .tell(&case.inputs)
                .and_then(|told| told.chances.get(&case.target).copied())
                .unwrap_or(0.0);
            -chance.max(SURE).ln()
        })
        .sum();
    sum / cases.len().max(1) as f64
}

fn kind_of(cases: &[&Case]) -> Kind {
    if cases.iter().any(|case| case.inputs.is_ranked()) {
        return Kind::Ranked;
    }
    let yes_or_no = |case: &&Case| matches!(case.target.as_str(), "true" | "false");
    if cases.iter().all(yes_or_no) {
        Kind::YesNo
    } else {
        Kind::Fixed
    }
}

fn blocks(inputs: &Inputs) -> Vec<&Named> {
    match inputs {
        Inputs::Plain(named) => vec![named],
        Inputs::PerOption(options) => options.values().collect(),
    }
}

#[derive(Default)]
struct Seen {
    times: usize,
    sum: f64,
    squares: f64,
    low: f64,
    high: f64,
}

fn inputs_of(cases: &[&Case]) -> Vec<Input> {
    let mut all = 0_usize;
    let mut seen: BTreeMap<&str, Seen> = BTreeMap::new();
    for named in cases.iter().flat_map(|case| blocks(&case.inputs)) {
        all += 1;
        for (name, value) in named {
            let of = seen.entry(name).or_default();
            of.times += 1;
            of.sum += value;
            of.squares += value * value;
            of.low = of.low.min(*value);
            of.high = of.high.max(*value);
        }
    }
    seen.into_iter()
        .filter_map(|(name, of)| {
            let mean = of.sum / all as f64;
            let spread = (of.squares / all as f64 - mean * mean).max(0.0).sqrt();
            (spread > FLAT && of.times >= SEEN_AT_LEAST).then(|| Input {
                name: name.to_owned(),
                always: of.times == all,
                low: of.low,
                high: of.high,
                spread,
            })
        })
        .collect()
}

fn sparse(inputs: &[Input], named: &Named) -> Vec<(usize, f64)> {
    scaled_inputs(inputs, named)
        .map(|(_, value)| value)
        .enumerate()
        .filter(|(_, value)| *value != 0.0)
        .collect()
}

fn rows_of(blank: &Model, cases: &[&Case], weight: fn(&Case) -> f64) -> Vec<Row> {
    cases
        .iter()
        .filter_map(|case| match &case.inputs {
            Inputs::Plain(named) => {
                let right = match blank.kind {
                    Kind::YesNo => usize::from(case.target == "true"),
                    _ => blank.answers.iter().position(|a| *a == case.target)?,
                };
                Some(Row {
                    weight: weight(case),
                    options: vec![sparse(&blank.inputs, named)],
                    right,
                })
            }
            Inputs::PerOption(options) => Some(Row {
                weight: weight(case),
                right: options.keys().position(|option| *option == case.target)?,
                options: options
                    .values()
                    .map(|named| sparse(&blank.inputs, named))
                    .collect(),
            }),
        })
        .collect()
}

type Place<'r> = Option<(usize, &'r [(usize, f64)])>;

struct Shape {
    kind: Kind,
    width: usize,
    rows: usize,
}

impl Shape {
    fn of(model: &Model) -> Self {
        Self {
            kind: model.kind,
            width: model.inputs.len() + 1,
            rows: match model.kind {
                Kind::Fixed => model.answers.len(),
                Kind::YesNo | Kind::Ranked => 1,
            },
        }
    }

    fn places<'r>(&self, row: &'r Row) -> Vec<Place<'r>> {
        match self.kind {
            Kind::YesNo => vec![None, Some((0, &row.options[0]))],
            Kind::Fixed => (0..self.rows)
                .map(|answer| Some((answer * self.width, row.options[0].as_slice())))
                .collect(),
            Kind::Ranked => row
                .options
                .iter()
                .map(|option| Some((0, option.as_slice())))
                .collect(),
        }
    }

    fn has_base(&self) -> bool {
        self.kind != Kind::Ranked
    }

    fn cost(&self, at: &[f64], rows: &[Row], pull: f64) -> (f64, Vec<f64>) {
        let mut slope = vec![0.0; at.len()];
        let mut cost = 0.0;
        for (index, (weight, slope)) in at.iter().zip(&mut slope).enumerate() {
            let is_base = index % self.width == self.width - 1;
            let pull = if is_base { PULL_ON_BASE } else { pull };
            cost += 0.5 * pull * weight * weight;
            *slope = pull * weight;
        }
        for row in rows {
            cost += self.add_row(at, row, &mut slope);
        }
        (cost, slope)
    }

    fn add_row(&self, at: &[f64], row: &Row, slope: &mut [f64]) -> f64 {
        let places = self.places(row);
        let base_at = |start: usize| start + self.width - 1;
        let scores: Vec<f64> = places
            .iter()
            .map(|place| {
                place.map_or(0.0, |(start, values)| {
                    let weighed: f64 = values.iter().map(|(i, v)| at[start + i] * v).sum();
                    weighed
                        + if self.has_base() {
                            at[base_at(start)]
                        } else {
                            0.0
                        }
                })
            })
            .collect();
        let highest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let whole: f64 = scores.iter().map(|score| (score - highest).exp()).sum();
        for (option, place) in places.iter().enumerate() {
            let Some((start, values)) = place else {
                continue;
            };
            let chance = (scores[option] - highest).exp() / whole;
            let error = row.weight * (chance - f64::from(u8::from(option == row.right)));
            for (i, value) in *values {
                slope[start + i] += error * value;
            }
            if self.has_base() {
                slope[base_at(*start)] += error;
            }
        }
        row.weight * (whole.ln() - (scores[row.right] - highest))
    }

    fn into_model(self, mut blank: Model, found: &[f64]) -> Model {
        blank.weights = Vec::with_capacity(self.rows);
        blank.base = Vec::with_capacity(self.rows);
        for row in found.chunks(self.width) {
            let (base, weights) = row.split_last().unwrap_or((&0.0, &[]));
            blank.weights.push(weights.to_vec());
            blank.base.push(if self.has_base() { *base } else { 0.0 });
        }
        blank
    }
}

fn with_temperature(mut model: Model, calibration: &[&Case]) -> (Model, f64) {
    model.temperature = 1.0;
    let mut trials: Vec<_> = TEMPERATURES
        .map(|step| (1.1_f64.powi(step), -0.0))
        .collect();
    for case in calibration {
        let scores = model.calibration_scores(&case.inputs, &case.target);
        for (temperature, total) in &mut trials {
            let chance = scores.as_ref().map_or(0.0, |s| s.chance(*temperature));
            *total -= chance.max(SURE).ln();
        }
    }
    let mut best = (f64::INFINITY, 1.0);
    for (temperature, total) in trials {
        let loss = total / calibration.len().max(1) as f64;
        if loss < best.0 {
            best = (loss, temperature);
        }
    }
    model.temperature = best.1;
    (model, best.0)
}

pub fn fit(train: &[&Case], calibration: &[&Case]) -> Option<Fitted> {
    let kind = kind_of(train);
    let answers: BTreeSet<&String> = train.iter().map(|case| &case.target).collect();
    let blank = Model {
        kind,
        inputs: inputs_of(train),
        answers: match kind {
            Kind::Fixed => answers.into_iter().cloned().collect(),
            Kind::YesNo => vec!["false".to_owned(), "true".to_owned()],
            Kind::Ranked => Vec::new(),
        },
        weights: Vec::new(),
        base: Vec::new(),
        temperature: 1.0,
        decides_from: NEVER,
        cutoffs: Cutoffs::none_needed(),
    };
    weighted(&blank, train, calibration, |_| 1.0)
}

pub(super) fn weighted(
    blank: &Model,
    train: &[&Case],
    calibration: &[&Case],
    weight: fn(&Case) -> f64,
) -> Option<Fitted> {
    let rows = rows_of(blank, train, weight);
    if blank.inputs.is_empty() || rows.is_empty() || calibration.is_empty() {
        return None;
    }
    let mut best: Option<Fitted> = None;
    let mut start = vec![0.0; Shape::of(blank).width * Shape::of(blank).rows];
    for pull in PULLS.into_iter().rev() {
        let shape = Shape::of(blank);
        start = lowest(start, |at| shape.cost(at, &rows, pull));
        let model = shape.into_model(blank.clone(), &start);
        let (model, calibration_log_loss) = with_temperature(model, calibration);
        if best
            .as_ref()
            .is_none_or(|best| calibration_log_loss < best.calibration_log_loss)
        {
            best = Some(Fitted {
                model,
                pull,
                calibration_log_loss,
            });
        }
    }
    best.map(|mut fitted| {
        fitted.model = fitted.model.rounded();
        fitted
    })
}
