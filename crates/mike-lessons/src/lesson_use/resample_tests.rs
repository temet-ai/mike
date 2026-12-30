use std::collections::BTreeMap;

use super::super::test_data::dice;
use super::*;

fn ranks(scores: &[f64]) -> Vec<f64> {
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

#[test]
fn auc_is_one_when_every_yes_is_above_every_no_and_a_half_for_ties() {
    assert_eq!(auc(&[(0.1, false), (0.2, false), (0.8, true)]), Some(1.0));
    assert_eq!(auc(&[(0.8, false), (0.1, true)]), Some(0.0));
    assert_eq!(auc(&[(0.5, false), (0.5, true), (0.5, false)]), Some(0.5));
    assert_eq!(auc(&[(0.5, true)]), None);
}

type Row = (i64, f64);

fn mean_by(rows: &[Row], family: impl Fn(&Row) -> i64) -> Option<Interval> {
    let [mean] = by_sums(
        rows,
        family,
        |(_, value)| [*value, 1.0],
        |[sum, count]| [ratio(*sum, *count)],
    );
    mean
}

#[test]
fn an_interval_is_the_same_each_time_and_wider_when_rows_share_a_group() {
    let rows: Vec<Row> = (0..200)
        .map(|n| (n, f64::from(u8::from(n % 4 == 0))))
        .collect();
    let apart = mean_by(&rows, |row| row.0);
    assert_eq!(apart, mean_by(&rows, |row| row.0));
    let shared = mean_by(&rows, |row| i64::from(row.1 > 0.5) + 2 * (row.0 % 5));
    let width = |found: Option<Interval>| found.map_or(0.0, |found| found.high - found.low);
    assert!(width(shared) > width(apart), "{shared:?} {apart:?}");
    assert_eq!(apart.map(|found| found.value), Some(0.25));
}

fn drawn_the_long_way<T>(
    rows: &[T],
    family: impl Fn(&T) -> i64,
    figure: impl Fn(&[&T]) -> Option<f64>,
) -> Option<Interval> {
    let mut families: BTreeMap<i64, Vec<&T>> = BTreeMap::new();
    for row in rows {
        families.entry(family(row)).or_default().push(row);
    }
    let families: Vec<Vec<&T>> = families.into_values().collect();
    let mut dice = Dice::new(SEED);
    let mut drawn = Vec::new();
    for _ in 0..RESAMPLES {
        let mut taken = Vec::new();
        for _ in 0..families.len() {
            taken.extend_from_slice(&families[dice.below(families.len())]);
        }
        drawn.extend(figure(&taken));
    }
    interval(figure(&rows.iter().collect::<Vec<_>>())?, drawn)
}

fn assert_near(found: Option<Interval>, wanted: Option<Interval>) {
    let (Some(found), Some(wanted)) = (found, wanted) else {
        panic!("{found:?} and {wanted:?}");
    };
    for (found, wanted) in [
        (found.value, wanted.value),
        (found.low, wanted.low),
        (found.high, wanted.high),
    ] {
        assert!((found - wanted).abs() < 1e-9, "{found} and {wanted}");
    }
}

#[test]
fn sums_per_family_give_what_drawing_whole_families_of_rows_gives() {
    let rows: Vec<Row> = (0..60).map(|n| (n % 13, dice(n, 3))).collect();
    let mean = |rows: &[&Row]| ratio(rows.iter().map(|(_, value)| value).sum(), rows.len() as f64);
    assert_near(
        mean_by(&rows, |row| row.0),
        drawn_the_long_way(&rows, |row| row.0, mean),
    );
}

#[test]
fn one_ranking_gives_what_ranking_every_draw_again_gives() {
    let rows: Vec<(i64, [f64; 2], bool)> = (0..60)
        .map(|n| {
            let score = |salt| (dice(n, salt) * 8.0).round() / 8.0;
            (n % 13, [score(4), score(5)], dice(n, 6) < 0.4)
        })
        .collect();
    let by_ranks = |rows: &[&(i64, [f64; 2], bool)], at: usize| {
        let scores: Vec<f64> = rows.iter().map(|(_, scores, _)| scores[at]).collect();
        let yes = rows.iter().filter(|(_, _, answer)| *answer).count() as f64;
        let no = rows.len() as f64 - yes;
        let sum: f64 = ranks(&scores)
            .iter()
            .zip(rows)
            .filter(|(_, (_, _, answer))| *answer)
            .map(|(rank, _)| rank)
            .sum();
        ratio(sum - yes * (yes + 1.0) / 2.0, yes * no)
    };
    let [first, difference] = by_ranking(
        &rows,
        |row| row.0,
        |(_, scores, answer)| (*scores, *answer),
        |[a, b]| [*a, a.zip(*b).map(|(a, b)| a - b)],
    );
    assert_near(
        first,
        drawn_the_long_way(&rows, |row| row.0, |rows| by_ranks(rows, 0)),
    );
    assert_near(
        difference,
        drawn_the_long_way(
            &rows,
            |row| row.0,
            |rows| Some(by_ranks(rows, 0)? - by_ranks(rows, 1)?),
        ),
    );
}
