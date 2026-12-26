use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::policy::Policy;

pub const DRAWS: usize = 4000;
pub const USUAL_DOUBT: f64 = 0.05;
pub const MOST_LOOKS: usize = 10;

pub type Costs = BTreeMap<String, f64>;

#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    pub group: usize,
    pub target: String,
    pub kind: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ClassFigures {
    pub cases: usize,
    pub before_right: usize,
    pub after_right: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub pairs: usize,
    pub groups: usize,
    pub missing: usize,
    pub before_right: usize,
    pub after_right: usize,
    pub wins: usize,
    pub losses: usize,
    pub ties: usize,
    pub before_cost: f64,
    pub gain: f64,
    pub gain_low: f64,
    pub gain_high: f64,
    pub certainty: f64,
    pub chance_of_luck: f64,
    pub by_answer: BTreeMap<String, ClassFigures>,
}

struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GroupSum {
    pub sum: f64,
    pub cases: usize,
}

pub fn doubt_after(looks: usize) -> f64 {
    USUAL_DOUBT / looks.saturating_add(1).min(MOST_LOOKS) as f64
}

pub fn interval(groups: &[GroupSum], doubt: f64, seed: u64) -> (f64, f64) {
    if groups.is_empty() {
        return (f64::NEG_INFINITY, f64::INFINITY);
    }
    let mut numbers = Numbers(seed);
    let count = groups.len() as u64;
    let mut means: Vec<f64> = (0..DRAWS)
        .map(|_| {
            let mut drawn = GroupSum::default();
            for _ in 0..groups.len() {
                let group = groups[(numbers.next() % count) as usize];
                drawn.sum += group.sum;
                drawn.cases += group.cases;
            }
            drawn.sum / drawn.cases.max(1) as f64
        })
        .collect();
    let tail = ((DRAWS as f64) * doubt / 2.0).floor() as usize;
    let low = *means.select_nth_unstable_by(tail, f64::total_cmp).1;
    let high = *means
        .select_nth_unstable_by(DRAWS - 1 - tail, f64::total_cmp)
        .1;
    (low, high)
}

pub fn chance_of_at_least(times: usize, of: usize, each: f64) -> f64 {
    if times == 0 || each >= 1.0 {
        return 1.0;
    }
    if each <= 0.0 || times > of {
        return 0.0;
    }
    let step = (each / (1.0 - each)).ln();
    let mut term = of as f64 * (1.0 - each).ln();
    let mut sum = 0.0;
    for heads in 0..=of {
        if heads >= times {
            sum += term.exp();
        }
        term += ((of - heads) as f64 / (heads + 1) as f64).ln() + step;
    }
    sum.min(1.0)
}

pub fn chance_of_as_many_wins(wins: usize, losses: usize) -> f64 {
    if wins <= losses {
        1.0
    } else {
        chance_of_at_least(wins, wins + losses, 0.5)
    }
}

pub fn cost(costs: &Costs, target: &str, answer: &str) -> f64 {
    if target == answer {
        0.0
    } else {
        costs.get(target).copied().unwrap_or(1.0)
    }
}

pub fn compare(pairs: &[Pair], costs: &Costs, doubt: f64, seed: u64) -> Comparison {
    let mut found = Comparison {
        certainty: 1.0 - doubt,
        ..Comparison::default()
    };
    let mut groups: BTreeMap<usize, GroupSum> = BTreeMap::new();
    let (mut before_cost, mut gained) = (0.0, 0.0);
    for pair in pairs {
        let (Some(before), Some(after)) = (&pair.before, &pair.after) else {
            found.missing += 1;
            continue;
        };
        found.pairs += 1;
        let was_right = *before == pair.target;
        let is_right = *after == pair.target;
        found.count(&pair.kind, was_right, is_right);
        let cost_before = cost(costs, &pair.target, before);
        let gain = cost_before - cost(costs, &pair.target, after);
        before_cost += cost_before;
        gained += gain;
        let group = groups.entry(pair.group).or_default();
        group.sum += gain;
        group.cases += 1;
    }
    let groups: Vec<GroupSum> = groups.into_values().collect();
    let won = groups.iter().filter(|group| group.sum > 0.0).count();
    let lost = groups.iter().filter(|group| group.sum < 0.0).count();
    found.groups = groups.len();
    found.before_cost = before_cost / found.pairs.max(1) as f64;
    found.gain = gained / found.pairs.max(1) as f64;
    if found.pairs > 0 {
        (found.gain_low, found.gain_high) = interval(&groups, doubt, seed);
    }
    found.chance_of_luck = chance_of_as_many_wins(won, lost);
    found
}

impl Comparison {
    fn count(&mut self, kind: &str, was_right: bool, is_right: bool) {
        let of_answer = self.by_answer.entry(kind.to_owned()).or_default();
        of_answer.cases += 1;
        of_answer.before_right += usize::from(was_right);
        of_answer.after_right += usize::from(is_right);
        self.before_right += usize::from(was_right);
        self.after_right += usize::from(is_right);
        match (was_right, is_right) {
            (false, true) => self.wins += 1,
            (true, false) => self.losses += 1,
            _ => self.ties += 1,
        }
    }

    pub fn worse_answers(&self, policy: &Policy) -> Vec<String> {
        self.by_answer
            .iter()
            .filter(|(answer, figures)| {
                let lost = figures.before_right as f64 - figures.after_right as f64;
                lost > policy.may_lose(answer, figures.cases)
            })
            .map(|(answer, _)| answer.clone())
            .collect()
    }
}
