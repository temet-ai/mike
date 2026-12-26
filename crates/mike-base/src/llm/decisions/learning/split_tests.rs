use std::collections::BTreeSet;

use serde_json::json;

use super::super::calibration::Calibration;
use super::super::case::{Evidence, cases_of, groups_in};
use super::super::made_up_cases::{day, evidence};
use super::{Policy, split};

fn at(rows: &mut Vec<Evidence>, when: i64, count: i64, whole: bool) {
    let start = rows.last().map_or(1, |row| row.id + 1);
    rows.extend((start..start + count).map(|id| {
        let mut row = evidence(id, day(when), json!({"n": id}), "true");
        row.whole_point = whole;
        row
    }));
}

#[test]
fn split_busy_weeks_wait_for_representative_families_in_both_windows() -> anyhow::Result<()> {
    let mut rows = Vec::new();
    at(&mut rows, 0, 1, false);
    at(&mut rows, 54, 1, true);
    at(&mut rows, 55, 21, true);
    at(&mut rows, 62, 10, true);
    at(&mut rows, 70, 10, true);
    at(&mut rows, 82, 10, true);
    at(&mut rows, 90, 30, false);
    rows[2].known_at = day(63);
    rows[3].group_key = rows[53].group_key.clone();
    let policy = Policy::default();
    let cases = cases_of(&rows, &BTreeSet::new());
    let found = split(&cases.usable, &policy).ok_or_else(|| anyhow::anyhow!("no split"))?;

    assert_eq!(found.windows.test_from, day(62));
    assert_eq!(found.windows.calibration_from, day(48));
    assert_eq!(found.test.len(), 60);
    assert_eq!(
        found.test.iter().filter(|case| case.whole_point).count(),
        30
    );
    assert_eq!(found.calibration.len(), 20);
    assert_eq!(Calibration::of(&found, &policy).missing, 0);
    assert_eq!(found.left_out.label_known_too_late, 1);
    assert_eq!(found.left_out.group_in_a_later_part, 1);
    assert_eq!(found.train.len(), 1);
    assert!(!found.train[0].whole_point);
    Ok(())
}

#[test]
fn split_repeated_family_cannot_fill_the_last_calibration_place() -> anyhow::Result<()> {
    let mut rows = Vec::new();
    at(&mut rows, 0, 1, true);
    at(&mut rows, 54, 1, true);
    at(&mut rows, 60, 9, true);
    at(&mut rows, 62, 10, true);
    at(&mut rows, 69, 10, false);
    let policy = Policy {
        min_test_groups: 10,
        min_class_examples: 9,
        ..Policy::default()
    };
    for row in &mut rows[2..11] {
        row.family = Some(format!("family:{}", row.id % 4));
    }
    let cases = cases_of(&rows, &BTreeSet::new());
    let found = split(&cases.usable, &policy).ok_or_else(|| anyhow::anyhow!("no split"))?;
    assert_eq!(found.windows.test_from, day(62));
    assert_eq!(found.windows.calibration_from, day(48));
    assert_eq!(groups_in(&found.calibration).len(), 5);
    assert_eq!(Calibration::of(&found, &policy).missing, 0);

    rows[1].known_at = day(63);
    let sparse = cases_of(&rows, &BTreeSet::new());
    let found = split(&sparse.usable, &policy).ok_or_else(|| anyhow::anyhow!("no split"))?;
    assert_eq!(found.calibration.len(), 9);
    assert_eq!(Calibration::of(&found, &policy).missing, 1);
    Ok(())
}

#[test]
fn split_one_family_cannot_fill_the_test_or_extend_it_past_four_weeks() -> anyhow::Result<()> {
    let mut rows = Vec::new();
    at(&mut rows, 0, 1, true);
    at(&mut rows, 61, 20, true);
    at(&mut rows, 62, 28, true);
    at(&mut rows, 90, 30, true);
    for row in rows.iter_mut().filter(|row| row.decided_at == day(90)) {
        row.family = Some("repeated".to_owned());
    }

    let policy = Policy::default();
    let cases = cases_of(&rows, &BTreeSet::new());
    let found = split(&cases.usable, &policy).ok_or_else(|| anyhow::anyhow!("no split"))?;
    assert_eq!(found.windows.test_from, day(62));
    assert_eq!(found.test.len(), 58);
    assert_eq!(groups_in(&found.test).len(), 29);
    assert_eq!(found.calibration.len(), 20);
    Ok(())
}
