use std::collections::BTreeMap;

use serde::Serialize;

use super::compare::{ClassFigures, GroupSum, Pair, chance_of_as_many_wins, cost, interval};
use super::policy::Policy;

#[derive(Debug, Serialize)]
pub(super) struct Bound {
    pub(super) gain_low: f64,
    pub(super) gain_high: f64,
    pub(super) gain: f64,
    pub(super) chance_of_luck: f64,
    pub(super) unknown: usize,
    pub(super) veto: Option<String>,
}

#[derive(Default)]
struct Totals<'a> {
    families: BTreeMap<usize, GroupSum>,
    by_answer: BTreeMap<&'a str, ClassFigures>,
    unknown: usize,
    gain: f64,
}

impl<'a> Totals<'a> {
    fn add(&mut self, group: usize, gain: f64) {
        let family = self.families.entry(group).or_default();
        family.cases += 1;
        family.sum += gain;
        self.gain += gain;
    }

    fn observe(&mut self, pair: &'a Pair, policy: &Policy, worst: f64) {
        let (Some(before), Some(after)) = (&pair.before, &pair.after) else {
            self.unknown += 1;
            self.add(pair.group, -worst);
            return;
        };
        let class = self.by_answer.entry(&pair.kind).or_default();
        class.cases += 1;
        class.before_right += usize::from(before == &pair.target);
        class.after_right += usize::from(after == &pair.target);
        let loss = |answer: &str| cost(&policy.error_costs, &pair.target, answer);
        self.add(pair.group, loss(before) - loss(after));
    }

    fn veto(&self, policy: &Policy, kinds: Option<&[&str]>) -> Option<String> {
        if self.unknown == 0 {
            return None;
        }
        if !policy.critical.is_empty() || !policy.never_wrongly.is_empty() {
            return Some("the missing outcomes could hide a forbidden mistake".to_owned());
        }
        let kinds = kinds.filter(|answers| !answers.is_empty());
        if kinds.is_none() && policy.protected.is_none() && policy.min_gain < 1.0 {
            return Some(
                "an answer seen only in missing outcomes could lose every case".to_owned(),
            );
        }
        let protected = policy.protected.iter().flatten().map(String::as_str);
        let answers = self
            .by_answer
            .keys()
            .copied()
            .chain(protected)
            .chain(kinds.into_iter().flatten().copied());
        for answer in answers {
            let class = self.by_answer.get(answer);
            let cases = class.map_or(0, |c| c.cases) + self.unknown;
            let lost = class.map_or(0.0, |c| c.before_right as f64 - c.after_right as f64);
            if lost + self.unknown as f64 > policy.may_lose(answer, cases) {
                return Some(format!(
                    "the missing outcomes could hide too many losses for {answer}"
                ));
            }
        }
        None
    }
}

pub(super) fn downside(
    pairs: &[Pair],
    unknown: &[usize],
    policy: &Policy,
    doubt: f64,
    seed: u64,
    kinds: Option<&[&str]>,
) -> Bound {
    let worst = policy.error_costs.values().copied().fold(1.0, f64::max);
    let mut totals = Totals::default();
    for pair in pairs {
        totals.observe(pair, policy, worst);
    }
    for &family in unknown {
        totals.unknown += 1;
        totals.add(family, -worst);
    }
    let veto = totals.veto(policy, kinds);
    let groups: Vec<_> = totals.families.into_values().collect();
    let won = groups.iter().filter(|g| g.sum > 0.0).count();
    let lost = groups.iter().filter(|g| g.sum < 0.0).count();
    let (gain_low, gain_high) = if groups.is_empty() {
        (0.0, 0.0)
    } else {
        interval(&groups, doubt, seed)
    };
    Bound {
        gain_low,
        gain_high,
        gain: totals.gain / (pairs.len() + unknown.len()).max(1) as f64,
        chance_of_luck: chance_of_as_many_wins(won, lost),
        unknown: totals.unknown,
        veto,
    }
}

#[cfg(test)]
#[path = "bound_tests.rs"]
mod tests;
