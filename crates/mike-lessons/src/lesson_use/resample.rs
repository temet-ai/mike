use super::measure::{Dice, Interval};

const RESAMPLES: usize = 1_000;
const SEED: u64 = 0x5eed_1e55_0a11_ce57;
const TAIL: f64 = 0.025;

struct Families {
    of_row: Vec<usize>,
    count: usize,
}

impl Families {
    fn of<T>(rows: &[T], family: impl Fn(&T) -> i64) -> Self {
        let named: Vec<i64> = rows.iter().map(family).collect();
        let mut each = named.clone();
        each.sort_unstable();
        each.dedup();
        Self {
            of_row: named
                .iter()
                .map(|name| each.partition_point(|other| other < name))
                .collect(),
            count: each.len(),
        }
    }
}

struct Found<const M: usize> {
    values: [Option<f64>; M],
    drawn: [Vec<f64>; M],
}

impl<const M: usize> Found<M> {
    fn new(values: [Option<f64>; M]) -> Self {
        Self {
            values,
            drawn: std::array::from_fn(|_| Vec::with_capacity(RESAMPLES)),
        }
    }

    fn add(&mut self, figures: [Option<f64>; M]) {
        for (drawn, figure) in self.drawn.iter_mut().zip(figures) {
            drawn.extend(figure);
        }
    }

    fn intervals(self) -> [Option<Interval>; M] {
        let mut values = self.values.into_iter();
        self.drawn
            .map(|drawn| interval(values.next().flatten()?, drawn))
    }
}

fn interval(value: f64, mut drawn: Vec<f64>) -> Option<Interval> {
    drawn.sort_unstable_by(f64::total_cmp);
    let last = drawn.len().max(1) - 1;
    let at = |share: f64| drawn.get((share * last as f64).round() as usize);
    Some(Interval {
        value,
        low: *at(TAIL)?,
        high: *at(1.0 - TAIL)?,
    })
}

pub fn ratio(part: f64, whole: f64) -> Option<f64> {
    (whole > 0.0).then(|| part / whole)
}

pub fn by_sums<T, const N: usize, const M: usize>(
    rows: &[T],
    family: impl Fn(&T) -> i64,
    parts: impl Fn(&T) -> [f64; N],
    figures: impl Fn(&[f64; N]) -> [Option<f64>; M],
) -> [Option<Interval>; M] {
    let families = Families::of(rows, family);
    let mut sums = vec![[0.0; N]; families.count];
    for (row, family) in rows.iter().zip(&families.of_row) {
        add(&mut sums[*family], &parts(row));
    }
    let mut all = [0.0; N];
    for sum in &sums {
        add(&mut all, sum);
    }
    let mut found = Found::new(figures(&all));
    let mut dice = Dice::new(SEED);
    for _ in 0..RESAMPLES {
        let mut drawn = [0.0; N];
        for _ in 0..families.count {
            add(&mut drawn, &sums[dice.below(families.count)]);
        }
        found.add(figures(&drawn));
    }
    found.intervals()
}

fn add<const N: usize>(to: &mut [f64; N], parts: &[f64; N]) {
    for i in 0..N {
        to[i] += parts[i];
    }
}

pub fn by_ranking<T, const N: usize, const M: usize>(
    rows: &[T],
    family: impl Fn(&T) -> i64,
    seen: impl Fn(&T) -> ([f64; N], bool),
    figures: impl Fn(&[Option<f64>; N]) -> [Option<f64>; M],
) -> [Option<Interval>; M] {
    let families = Families::of(rows, family);
    let seen: Vec<([f64; N], bool)> = rows.iter().map(seen).collect();
    let rankings: [Ranking; N] = std::array::from_fn(|score| {
        Ranking::of(
            seen.iter()
                .zip(&families.of_row)
                .map(|((scores, answer), family)| (scores[score], *answer, *family)),
        )
    });
    let measured = |times: &[f64]| figures(&std::array::from_fn(|at| rankings[at].auc(times)));
    let mut times = vec![1.0; families.count];
    let mut found = Found::new(measured(&times));
    let mut dice = Dice::new(SEED);
    for _ in 0..RESAMPLES {
        times.fill(0.0);
        for _ in 0..families.count {
            times[dice.below(families.count)] += 1.0;
        }
        found.add(measured(&times));
    }
    found.intervals()
}

struct Ranked {
    family: usize,
    answer: bool,
    is_above_the_last: bool,
}

struct Ranking(Vec<Ranked>);

impl Ranking {
    fn of(rows: impl Iterator<Item = (f64, bool, usize)>) -> Self {
        let mut rows: Vec<(f64, bool, usize)> = rows.collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut last = f64::NEG_INFINITY;
        Self(
            rows.into_iter()
                .map(|(score, answer, family)| {
                    let is_above_the_last = score > last;
                    last = score;
                    Ranked {
                        family,
                        answer,
                        is_above_the_last,
                    }
                })
                .collect(),
        )
    }

    fn auc(&self, times: &[f64]) -> Option<f64> {
        let (mut won, mut yes, mut no_below) = (0.0, 0.0, 0.0);
        let (mut yes_here, mut no_here) = (0.0, 0.0);
        for row in &self.0 {
            if row.is_above_the_last {
                won += yes_here * (no_below + 0.5 * no_here);
                yes += yes_here;
                no_below += no_here;
                (yes_here, no_here) = (0.0, 0.0);
            }
            if row.answer {
                yes_here += times[row.family];
            } else {
                no_here += times[row.family];
            }
        }
        won += yes_here * (no_below + 0.5 * no_here);
        yes += yes_here;
        no_below += no_here;
        (yes > 0.0 && no_below > 0.0).then(|| won / (yes * no_below))
    }
}

pub fn auc(scored: &[(f64, bool)]) -> Option<f64> {
    Ranking::of(scored.iter().map(|(score, answer)| (*score, *answer, 0))).auc(&[1.0])
}

#[cfg(test)]
#[path = "resample_tests.rs"]
mod tests;
