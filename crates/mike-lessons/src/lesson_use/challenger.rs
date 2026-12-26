use serde::Serialize;

use super::examples::Example;
use super::fit::{Heads, loss};
use super::measure::Interval;
use super::resample::{by_sums, ratio};
use crate::lesson_cache::selection_model::{Cuts, ModelKind, SelectionModel};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Challenger {
    pub kind: ModelKind,
    pub gain_over_the_share_where_chosen: Option<Interval>,
    pub gain_over_the_share_on_the_test: Option<Interval>,
}

pub struct Chosen {
    pub model: SelectionModel,
    pub share: SelectionModel,
    pub report: Challenger,
}

impl Challenger {
    pub fn loses_to_the_share(&self) -> bool {
        self.kind == ModelKind::AllInputs && !is_sure(self.gain_over_the_share_on_the_test)
    }
}

fn is_sure(gain: Option<Interval>) -> bool {
    gain.is_some_and(|gain| gain.low > 0.0)
}

pub fn choose(heads: Heads, (calibration, test): (&[Example], &[Example])) -> Chosen {
    let share = SelectionModel::share_of_each_lesson(heads.used.clone(), heads.priors);
    let all = SelectionModel::new(heads.applicable, heads.used, heads.priors, Cuts::default());
    let chosen_on = gain(&all, &share, calibration);
    let tested_on = gain(&all, &share, test);
    let model = if is_sure(chosen_on) {
        all
    } else {
        share.clone()
    };
    Chosen {
        report: Challenger {
            kind: model.kind,
            gain_over_the_share_where_chosen: chosen_on,
            gain_over_the_share_on_the_test: tested_on,
        },
        model,
        share,
    }
}

fn gain(all: &SelectionModel, share: &SelectionModel, rows: &[Example]) -> Option<Interval> {
    let settled: Vec<(&Example, f64)> = rows
        .iter()
        .filter_map(|row| {
            let applied = row.said.applied?;
            let lost =
                |model: &SelectionModel| loss(model.chances(&row.inputs).applicable, applied);
            Some((row, lost(share) - lost(all)))
        })
        .collect();
    let [gained] = by_sums(
        &settled,
        |(row, _)| row.family_id,
        |(row, gain)| [row.weight() * gain, row.weight()],
        |[gained, weights]| [ratio(*gained, *weights)],
    );
    gained
}
