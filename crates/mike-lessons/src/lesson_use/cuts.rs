use std::collections::{BTreeSet, HashMap};

use super::LEAST_OF_EACH;
use super::examples::Example;
use super::fit::{heads, loss};
use crate::lesson_cache::selection_model::{Cut, Cuts, ModelKind, SelectionModel};

const FOLDS: usize = 5;
const LOSS_AIMED_AT: f64 = 0.02;
const NEARLY_THE_MOST: f64 = 0.9;
const MORE_LIKELY_THAN_NOT: f64 = 0.5;
pub const AN_APPLYING_ONE_COSTS: f64 = 10.0;
const WORTH_LESS_THAN_IT_COSTS: f64 = 1.0 / (1.0 + AN_APPLYING_ONE_COSTS);

#[derive(Debug, Clone, Copy)]
struct Seen<'a> {
    row: &'a Example,
    applied: bool,
    worth: f64,
    applicable: f64,
    decided: bool,
}

pub fn learn(train: &[Example]) -> SelectionModel {
    let [all, share] = KINDS.map(|kind| on_sessions_not_learnt_from(train, kind));
    let (kind, seen) = if lost(&all) < lost(&share) {
        (ModelKind::AllInputs, all)
    } else {
        (ModelKind::ShareOfEachLesson, share)
    };
    SelectionModel {
        cuts: cuts(&seen),
        ..model(kind, train)
    }
}

const KINDS: [ModelKind; 2] = [ModelKind::AllInputs, ModelKind::ShareOfEachLesson];

fn model(kind: ModelKind, train: &[Example]) -> SelectionModel {
    let heads = heads(train);
    match kind {
        ModelKind::AllInputs => {
            SelectionModel::new(heads.applicable, heads.used, heads.priors, Cuts::default())
        }
        ModelKind::ShareOfEachLesson => {
            SelectionModel::share_of_each_lesson(heads.used, heads.priors)
        }
    }
}

fn on_sessions_not_learnt_from(train: &[Example], kind: ModelKind) -> Vec<Seen<'_>> {
    let families: BTreeSet<i64> = train.iter().map(|row| row.family_id).collect();
    let fold: HashMap<i64, usize> = families
        .into_iter()
        .enumerate()
        .map(|(at, family)| (family, at % FOLDS))
        .collect();
    let of = |row: &Example| fold.get(&row.family_id).copied().unwrap_or_default();
    (0..FOLDS)
        .flat_map(|held| {
            let others: Vec<Example> = train
                .iter()
                .filter(|row| of(row) != held)
                .cloned()
                .collect();
            let model = model(kind, &others);
            train
                .iter()
                .filter(move |row| of(row) == held)
                .filter_map(move |row| {
                    let chances = model.chances(&row.inputs);
                    Some(Seen {
                        row,
                        applied: row.said.applied?,
                        worth: chances.worth(),
                        applicable: chances.applicable,
                        decided: model.decides_about(&row.inputs),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn lost(seen: &[Seen<'_>]) -> f64 {
    let each = seen.iter().map(|one| loss(one.applicable, one.applied));
    each.sum::<f64>() / seen.len().max(1) as f64
}

fn cuts(seen: &[Seen<'_>]) -> Cuts {
    let of = |warm: bool| {
        let slice: Vec<Seen<'_>> = seen
            .iter()
            .filter(|one| one.row.inputs.record.is_warm() == warm)
            .copied()
            .collect();
        let applied = slice.iter().filter(|one| one.applied).count();
        if applied.min(slice.len() - applied) < LEAST_OF_EACH {
            cut(seen)
        } else {
            cut(&slice)
        }
    };
    Cuts {
        warm: of(true),
        cold: of(false),
    }
}

fn cut(seen: &[Seen<'_>]) -> Cut {
    let hold_below = cheapest_hold(seen);
    let keep_from =
        lowest_keep(seen).map(|from| hold_below.map_or(from, |below: f64| from.max(below)));
    Cut {
        hold_below,
        keep_from,
    }
}

struct Step {
    below: f64,
    lost: f64,
    gained: f64,
}

fn cheapest_hold(seen: &[Seen<'_>]) -> Option<f64> {
    let steps = steps(seen);
    let allowed = || steps.iter().take_while(|step| step.lost <= LOSS_AIMED_AT);
    let most = allowed().map(|step| step.gained).fold(0.0, f64::max);
    allowed()
        .find(|step| step.gained > 0.0 && step.gained >= NEARLY_THE_MOST * most)
        .map(|step| step.below)
}

fn by_worth<'a>(seen: &[Seen<'a>]) -> Vec<Seen<'a>> {
    let mut order: Vec<Seen<'a>> = seen.iter().filter(|one| one.decided).copied().collect();
    order.sort_by(|a, b| a.worth.total_cmp(&b.worth));
    order
}

fn steps(seen: &[Seen<'_>]) -> Vec<Step> {
    let applied = seen.iter().filter(|one| one.applied);
    let all_applied = applied.map(|one| one.row.weight()).sum::<f64>().max(1.0);
    let (mut lost, mut spared) = (0.0, 0.0);
    let mut last = f64::NEG_INFINITY;
    let mut steps = Vec::with_capacity(seen.len());
    let unlikely = by_worth(seen)
        .into_iter()
        .take_while(|one| one.worth < WORTH_LESS_THAN_IT_COSTS);
    for one in unlikely {
        if one.worth > last {
            steps.push(Step {
                below: f64::midpoint(last.max(0.0), one.worth),
                lost: lost / all_applied,
                gained: spared - AN_APPLYING_ONE_COSTS * lost,
            });
        }
        last = one.worth;
        if one.applied {
            lost += one.row.weight();
        } else {
            spared += one.row.weight();
        }
    }
    steps.push(Step {
        below: WORTH_LESS_THAN_IT_COSTS,
        lost: lost / all_applied,
        gained: spared - AN_APPLYING_ONE_COSTS * lost,
    });
    steps
}

fn lowest_keep(seen: &[Seen<'_>]) -> Option<f64> {
    let sent: Vec<&Seen<'_>> = seen.iter().filter(|one| one.row.was_chosen()).collect();
    let today = sent.iter().filter(|one| one.applied).count() as f64 / sent.len().max(1) as f64;
    let mut order = by_worth(seen);
    order.retain(|one| one.worth >= MORE_LIKELY_THAN_NOT);
    order.reverse();
    let (mut applied, mut lowest) = (0.0, None);
    for (at, one) in order.iter().enumerate() {
        applied += f64::from(u8::from(one.applied));
        let is_last_of_its_worth = order.get(at + 1).is_none_or(|next| next.worth < one.worth);
        let is_as_good = applied / (at + 1) as f64 >= today.max(MORE_LIKELY_THAN_NOT);
        if is_last_of_its_worth && is_as_good && at + 1 >= LEAST_OF_EACH {
            lowest = Some(one.worth);
        }
    }
    lowest
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod tests;
