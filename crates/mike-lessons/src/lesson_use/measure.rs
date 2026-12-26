use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    pub value: f64,
    pub low: f64,
    pub high: f64,
}

const Z: f64 = 1.96;

pub fn share_between(share: f64, groups: usize) -> (f64, f64) {
    if groups == 0 {
        return (0.0, 1.0);
    }
    let (n, z2) = (groups as f64, Z * Z);
    let middle = share + z2 / (2.0 * n);
    let spread = Z * (share * (1.0 - share) / n + z2 / (4.0 * n * n)).sqrt();
    let whole = 1.0 + z2 / n;
    (
        ((middle - spread) / whole).max(0.0),
        ((middle + spread) / whole).min(1.0),
    )
}

impl Interval {
    pub fn no_narrower_than_between(
        self,
        (a, of_a): (f64, usize),
        (b, of_b): (f64, usize),
    ) -> Self {
        let (low_a, high_a) = share_between(a, of_a);
        let (low_b, high_b) = share_between(b, of_b);
        Self {
            low: self.low.min(self.value - (a - low_a).hypot(high_b - b)),
            high: self.high.max(self.value + (high_a - a).hypot(b - low_b)),
            ..self
        }
    }

    pub fn no_narrower_than(self, groups: usize) -> Self {
        let (low, high) = share_between(self.value, groups);
        Self {
            low: self.low.min(low),
            high: self.high.max(high),
            ..self
        }
    }
}

pub(super) struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for last in (1..items.len()).rev() {
            items.swap(last, self.below(last + 1));
        }
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

pub fn ranks(scores: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|a, b| scores[*a].total_cmp(&scores[*b]));
    let mut ranks = vec![0.0; scores.len()];
    let mut from = 0;
    while from < order.len() {
        let mut to = from;
        while to + 1 < order.len() && scores[order[to + 1]] == scores[order[from]] {
            to += 1;
        }
        let shared = (from + to) as f64 / 2.0 + 1.0;
        for at in &order[from..=to] {
            ranks[*at] = shared;
        }
        from = to + 1;
    }
    ranks
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub from: f64,
    pub to: f64,
    pub said: f64,
    pub yes: usize,
    pub of: usize,
}

const BANDS: usize = 5;

pub fn bands(scored: &[(f64, bool)]) -> Vec<Band> {
    let mut rows = scored.to_vec();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    (0..BANDS)
        .filter_map(|band| {
            let rows = rows.get(rows.len() * band / BANDS..rows.len() * (band + 1) / BANDS)?;
            Some(Band {
                from: rows.first()?.0,
                to: rows.last()?.0,
                said: rows.iter().map(|(score, _)| score).sum::<f64>() / rows.len() as f64,
                yes: rows.iter().filter(|(_, answer)| *answer).count(),
                of: rows.len(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
