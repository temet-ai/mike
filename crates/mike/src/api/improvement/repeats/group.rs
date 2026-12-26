use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveTime, Utc};
use uuid::Uuid;

const LANES: usize = 8;
const BLOCK: usize = 32;
pub(super) const APART: f32 = -1.0;

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a_lanes, a_rest) = a.as_chunks::<LANES>();
    let (b_lanes, b_rest) = b.as_chunks::<LANES>();
    let mut sums = [0.0f32; LANES];
    for (a, b) in a_lanes.iter().zip(b_lanes) {
        for ((sum, a), b) in sums.iter_mut().zip(a).zip(b) {
            *sum += a * b;
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    sums.iter().sum::<f32>() + rest
}

pub(super) fn cosine_matrix(vectors: &[&[f32]]) -> Vec<Vec<f32>> {
    let n = vectors.len();
    let mut sim = vec![vec![0.0f32; n]; n];
    let blocks = || {
        (0..n)
            .step_by(BLOCK)
            .map(|from| from..(from + BLOCK).min(n))
    };
    for (at, rows) in blocks().enumerate() {
        for columns in blocks().skip(at) {
            for i in rows.clone() {
                for j in columns.start.max(i + 1)..columns.end {
                    let cosine = dot(vectors[i], vectors[j]);
                    sim[i][j] = cosine;
                    sim[j][i] = cosine;
                }
            }
        }
    }
    for (i, row) in sim.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    sim
}

pub(super) fn occasions(oldest_first: &[(Uuid, DateTime<Utc>)]) -> usize {
    let mut begun: HashMap<Uuid, DateTime<Utc>> = HashMap::new();
    let mut count = 0;
    for &(session, at) in oldest_first {
        let is_new = begun
            .get(&session)
            .is_none_or(|since| at - *since > Duration::hours(1));
        if is_new {
            begun.insert(session, at);
            count += 1;
        }
    }
    count
}

pub(super) fn star_groups(sim: &[Vec<f32>], threshold: f32) -> Vec<Vec<usize>> {
    let n = sim.len();
    let near = |i: usize, j: usize| i != j && sim[i][j] >= threshold;
    let mut seeds: Vec<usize> = (0..n).collect();
    let degree: Vec<usize> = (0..n)
        .map(|i| (0..n).filter(|&j| near(i, j)).count())
        .collect();
    seeds.sort_by(|a, b| degree[*b].cmp(&degree[*a]).then(a.cmp(b)));
    let mut unassigned = vec![true; n];
    let mut groups = Vec::new();
    for seed in seeds {
        if !unassigned[seed] || degree[seed] == 0 {
            continue;
        }
        let mut near_seed: Vec<usize> =
            (0..n).filter(|&j| unassigned[j] && near(seed, j)).collect();
        near_seed.sort_by(|a, b| sim[seed][*b].total_cmp(&sim[seed][*a]).then(a.cmp(b)));
        let mut group = vec![seed];
        for member in near_seed {
            if group.iter().all(|&taken| sim[taken][member] > APART) {
                group.push(member);
            }
        }
        if group.len() == 1 {
            continue;
        }
        group[1..].sort_unstable();
        for &m in &group {
            unassigned[m] = false;
        }
        groups.push(group);
    }
    groups
}

pub(super) fn week_starts(now: DateTime<Utc>, weeks: i64) -> Vec<DateTime<Utc>> {
    let tomorrow = now.date_naive().and_time(NaiveTime::MIN).and_utc() + Duration::days(1);
    (0..weeks)
        .rev()
        .map(|i| tomorrow - Duration::weeks(i + 1))
        .collect()
}

pub(super) fn weekly_counts(ats: &[DateTime<Utc>], starts: &[DateTime<Utc>]) -> Vec<u32> {
    let mut counts = vec![0u32; starts.len()];
    for at in ats {
        let slot = starts.iter().rposition(|start| at >= start);
        if let Some(i) = slot
            && *at < starts[i] + Duration::weeks(1)
        {
            counts[i] += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn unit(x: f32, y: f32) -> Vec<f32> {
        let norm = (x * x + y * y).sqrt();
        vec![x / norm, y / norm]
    }

    #[test]
    fn cosine_matrix_is_symmetric_with_unit_diagonal() {
        let a = unit(1.0, 0.0);
        let b = unit(1.0, 1.0);
        let sim = cosine_matrix(&[a.as_slice(), b.as_slice()]);
        assert!((sim[0][0] - 1.0).abs() < 1e-6);
        assert!((sim[0][1] - sim[1][0]).abs() < 1e-6);
        assert!((sim[0][1] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3);
    }

    #[test]
    fn cosine_matrix_over_several_blocks_equals_the_product_of_each_pair() {
        let (n, length) = (2 * BLOCK + 3, 2 * LANES + 5);
        let vectors: Vec<Vec<f32>> = (0..n)
            .map(|i| (0..length).map(|k| ((i * 7 + k * 3) % 11) as f32).collect())
            .collect();
        let slices: Vec<&[f32]> = vectors.iter().map(Vec::as_slice).collect();
        let product = |i: usize, j: usize| -> f32 {
            vectors[i].iter().zip(&vectors[j]).map(|(a, b)| a * b).sum()
        };

        let sim = cosine_matrix(&slices);

        for (i, row) in sim.iter().enumerate() {
            let expected: Vec<f32> = (0..n)
                .map(|j| if i == j { 1.0 } else { product(i, j) })
                .collect();
            assert_eq!(*row, expected);
        }
    }

    #[test]
    fn occasions_in_one_session_within_an_hour_count_once() {
        let at = |hour, minute| Utc.with_ymd_and_hms(2026, 10, 1, hour, minute, 0).unwrap();
        let (one, other) = (Uuid::from_u128(1), Uuid::from_u128(2));

        assert_eq!(occasions(&[]), 0);
        assert_eq!(
            occasions(&[(one, at(9, 0)), (one, at(9, 30)), (one, at(10, 0))]),
            1
        );
        assert_eq!(occasions(&[(one, at(9, 0)), (one, at(10, 1))]), 2);
        assert_eq!(
            occasions(&[(one, at(9, 0)), (other, at(9, 1)), (one, at(9, 2))]),
            2
        );
    }

    #[test]
    fn star_groups_take_members_near_the_seed_and_never_chain_past_it() {
        let sim = vec![
            vec![1.0, 0.9, 0.5, 0.1],
            vec![0.9, 1.0, 0.9, 0.1],
            vec![0.5, 0.9, 1.0, 0.1],
            vec![0.1, 0.1, 0.1, 1.0],
        ];
        let groups = star_groups(&sim, 0.8);
        assert_eq!(groups, vec![vec![1, 0, 2]]);
    }

    #[test]
    fn star_groups_never_hold_two_messages_known_to_differ() {
        let mut sim = vec![vec![0.9; 4]; 4];
        sim[1][2] = APART;
        sim[2][1] = APART;
        sim[0][2] = 0.95;
        sim[2][0] = 0.95;
        let groups = star_groups(&sim, 0.8);
        assert_eq!(groups, vec![vec![0, 2, 3]]);
        assert!(groups.iter().all(|g| !(g.contains(&1) && g.contains(&2))));
    }

    #[test]
    fn star_groups_leave_singletons_out() {
        let sim = vec![vec![1.0, 0.2], vec![0.2, 1.0]];
        assert!(star_groups(&sim, 0.8).is_empty());
    }

    #[test]
    fn week_starts_end_with_the_week_that_holds_today() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 14, 0, 0).unwrap();
        let starts = week_starts(now, 2);
        assert_eq!(
            starts,
            vec![
                Utc.with_ymd_and_hms(2026, 10, 3, 0, 0, 0).unwrap(),
                Utc.with_ymd_and_hms(2026, 10, 10, 0, 0, 0).unwrap(),
            ]
        );
        assert!(now < starts[1] + Duration::weeks(1));
    }

    #[test]
    fn weekly_counts_put_each_message_in_its_week_and_drop_older_ones() {
        let now = Utc.with_ymd_and_hms(2026, 10, 16, 14, 0, 0).unwrap();
        let starts = week_starts(now, 2);
        let ats = vec![
            Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 10, 4, 9, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 10, 16, 9, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 10, 15, 9, 0, 0).unwrap(),
        ];
        assert_eq!(weekly_counts(&ats, &starts), vec![1, 2]);
    }
}
