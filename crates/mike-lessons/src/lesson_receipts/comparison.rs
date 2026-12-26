use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

const FEWEST_SESSIONS: usize = 30;
const TWO_SIDED_95: f64 = 1.96;
const MOST_WEIGHT_TIMES_MEAN: f64 = 3.0;
const UNEVEN_LOSS: f64 = 0.10;

#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub session: String,
    pub chance: f64,
    pub drawn: bool,
    pub value: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Arm {
    pub assigned: usize,
    pub measured: usize,
    pub sessions: usize,
    pub yes: usize,
    pub rate: Option<f64>,
    pub effective_size: f64,
    pub largest_weight_share: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    TooFewSessions,
    NoDifferenceShown,
    MoreWhenSent,
    LessWhenSent,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub sent: Arm,
    pub kept_back: Arm,
    pub difference: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
    pub difference_with_capped_weights: Option<f64>,
    pub uneven_loss: bool,
    pub finding: Finding,
}

struct Weighed<'a> {
    session: &'a str,
    weight: f64,
    value: f64,
}

fn weighed(units: &[Unit], drawn: bool) -> Vec<Weighed<'_>> {
    units
        .iter()
        .filter(|unit| unit.drawn == drawn && unit.chance > 0.0 && unit.chance < 1.0)
        .filter_map(|unit| {
            let of_this_arm = if drawn {
                unit.chance
            } else {
                1.0 - unit.chance
            };
            Some(Weighed {
                session: &unit.session,
                weight: 1.0 / of_this_arm,
                value: f64::from(u8::from(unit.value?)),
            })
        })
        .collect()
}

fn mean(weighed: &[Weighed<'_>], cap: f64) -> Option<f64> {
    let total: f64 = weighed.iter().map(|one| one.weight.min(cap)).sum();
    let sum: f64 = weighed
        .iter()
        .map(|one| one.weight.min(cap) * one.value)
        .sum();
    (total > 0.0).then(|| sum / total)
}

fn capped_mean(weighed: &[Weighed<'_>]) -> Option<f64> {
    let total: f64 = weighed.iter().map(|one| one.weight).sum();
    mean(
        weighed,
        MOST_WEIGHT_TIMES_MEAN * total / weighed.len().max(1) as f64,
    )
}

fn arm(units: &[Unit], drawn: bool, weighed: &[Weighed<'_>]) -> Arm {
    let total: f64 = weighed.iter().map(|one| one.weight).sum();
    let squares: f64 = weighed.iter().map(|one| one.weight * one.weight).sum();
    let largest = weighed.iter().map(|one| one.weight).fold(0.0, f64::max);
    let share = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };
    Arm {
        assigned: units.iter().filter(|unit| unit.drawn == drawn).count(),
        measured: weighed.len(),
        sessions: weighed
            .iter()
            .map(|one| one.session)
            .collect::<BTreeSet<_>>()
            .len(),
        yes: weighed.iter().filter(|one| one.value > 0.0).count(),
        rate: mean(weighed, f64::INFINITY),
        effective_size: share(total * total, squares),
        largest_weight_share: share(largest, total),
    }
}

fn error_by_session(sent: &[Weighed<'_>], kept: &[Weighed<'_>]) -> Option<f64> {
    let mut pulls: BTreeMap<&str, f64> = BTreeMap::new();
    for (arm, sign) in [(sent, 1.0), (kept, -1.0)] {
        let total: f64 = arm.iter().map(|one| one.weight).sum();
        let centre = mean(arm, f64::INFINITY)?;
        for one in arm {
            *pulls.entry(one.session).or_default() +=
                sign * one.weight * (one.value - centre) / total;
        }
    }
    let groups = pulls.len() as f64;
    let squares: f64 = pulls.values().map(|pull| pull * pull).sum();
    (groups > 1.0).then(|| (squares * groups / (groups - 1.0)).sqrt())
}

fn lost(arm: &Arm) -> f64 {
    if arm.assigned == 0 {
        return 0.0;
    }
    1.0 - arm.measured as f64 / arm.assigned as f64
}

pub fn compare(units: &[Unit]) -> Comparison {
    let (sent, kept) = (weighed(units, true), weighed(units, false));
    let arms = (arm(units, true, &sent), arm(units, false, &kept));
    let minus = |a: Option<f64>, b: Option<f64>| Some(a? - b?);
    let difference = minus(arms.0.rate, arms.1.rate);
    let reach = error_by_session(&sent, &kept).map(|error| TWO_SIDED_95 * error);
    let (low, high) = (
        minus(difference, reach),
        difference.zip(reach).map(|(a, b)| a + b),
    );
    let enough = arms.0.sessions.min(arms.1.sessions) >= FEWEST_SESSIONS;
    let finding = match (enough, low, high) {
        (false, ..) => Finding::TooFewSessions,
        (true, Some(low), _) if low > 0.0 => Finding::MoreWhenSent,
        (true, _, Some(high)) if high < 0.0 => Finding::LessWhenSent,
        _ => Finding::NoDifferenceShown,
    };
    Comparison {
        uneven_loss: (lost(&arms.0) - lost(&arms.1)).abs() > UNEVEN_LOSS,
        sent: arms.0,
        kept_back: arms.1,
        difference,
        low,
        high,
        difference_with_capped_weights: minus(capped_mean(&sent), capped_mean(&kept)),
        finding,
    }
}

#[cfg(test)]
#[path = "comparison_tests.rs"]
mod tests;
