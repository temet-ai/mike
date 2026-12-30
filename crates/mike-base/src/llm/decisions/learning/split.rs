use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::case::{Case, Cases, groups_in};
use super::census::Census;
use super::policy::Policy;

const WEEK_DAYS: i64 = 7;
const MOST_WEEKS: i64 = 4;
const SHORT_HISTORY_DAYS: i64 = 21;
const CALIBRATION_WANTED: usize = 20;
const LENT_ONE_IN: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Windows {
    pub from: DateTime<Utc>,
    pub calibration_from: DateTime<Utc>,
    pub test_from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub whole_weeks: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub label_known_too_late: usize,
    pub group_in_a_later_part: usize,
    pub training_only: usize,
}

#[derive(Debug, Clone)]
pub struct Split<'a> {
    pub(super) census: Option<&'a Census>,
    pub windows: Windows,
    pub train: Vec<&'a Case>,
    pub calibration: Vec<&'a Case>,
    pub test: Vec<&'a Case>,
    pub reserved: Vec<&'a Case>,
    pub left_out: LeftOut,
}

pub(super) struct Minimum {
    rows: usize,
    groups: usize,
}

impl Minimum {
    pub(super) fn calibration(policy: &Policy) -> Self {
        Self {
            rows: policy.class_examples(),
            groups: policy.test_groups().div_ceil(2),
        }
    }

    pub(super) fn missing(&self, rows: usize, groups: usize) -> usize {
        self.rows
            .saturating_sub(rows)
            .max(self.groups.saturating_sub(groups))
    }
}

fn start_with_enough<'a>(
    newest_first: impl Iterator<Item = &'a Case>,
    to: DateTime<Utc>,
    span: Duration,
    minimum: Minimum,
) -> DateTime<Utc> {
    if span < Duration::days(SHORT_HISTORY_DAYS) {
        return to - span / 4;
    }
    let oldest = to - Duration::days(MOST_WEEKS * WEEK_DAYS);
    let mut cases = newest_first
        .take_while(|case| case.decided_at >= oldest)
        .filter(|case| case.whole_point)
        .peekable();
    let mut groups = BTreeSet::new();
    let mut rows = 0;
    let mut best = to - Duration::days(WEEK_DAYS);
    let mut support = (0, 0);
    for weeks in 1..=MOST_WEEKS {
        let from = to - Duration::days(weeks * WEEK_DAYS);
        while let Some(case) = cases.next_if(|case| case.decided_at >= from) {
            groups.insert(case.group);
            rows += 1;
        }
        if minimum.missing(rows, groups.len()) == 0 {
            return from;
        }
        let seen = (groups.len().min(minimum.groups), rows.min(minimum.rows));
        if seen > support {
            support = seen;
            best = from;
        }
    }
    best
}

pub fn split<'a>(cases: &'a [Case], policy: &Policy) -> Option<Split<'a>> {
    divided(cases, policy, None)
}

pub(super) fn for_study<'a>(cases: &'a Cases, policy: &Policy) -> Option<Split<'a>> {
    let ordinary = split(&cases.usable, policy)?;
    if cases.census.items.is_empty() || representative(&ordinary, policy) {
        return Some(ordinary);
    }
    divided(&cases.usable, policy, Some(&cases.census))
}

fn representative(parts: &Split<'_>, policy: &Policy) -> bool {
    let count = |cases: &[&Case]| {
        let whole = super::calibration::whole_point(cases);
        (whole.len(), groups_in(&whole).len())
    };
    let (rows, groups) = count(&parts.calibration);
    Minimum::calibration(policy).missing(rows, groups) == 0
        && count(&parts.test).1 >= policy.test_groups()
}

fn divided<'a>(
    cases: &'a [Case],
    policy: &Policy,
    census: Option<&'a Census>,
) -> Option<Split<'a>> {
    let (notes, ordinary): (Vec<_>, Vec<_>) = cases.iter().partition(|case| case.only_trains());
    let (reserved, open): (Vec<&Case>, Vec<&Case>) =
        ordinary.into_iter().partition(|case| case.reserved);
    let (first, last) = (open.first()?.decided_at, open.last()?.decided_at);
    let last = census
        .and_then(|live| live.items.last())
        .map_or(last, |i| i.first_asked_at.max(last));
    let first = census
        .and_then(|live| live.items.first())
        .map_or(first, |i| i.first_asked_at.min(first));
    let span = last - first;
    let width = (span / 4).min(Duration::days(WEEK_DAYS));
    let test_from = if census.is_some() {
        last - width
    } else {
        start_with_enough(
            open.iter().rev().copied(),
            last,
            span,
            Minimum {
                rows: 0,
                groups: policy.test_groups(),
            },
        )
    };
    let at = open.partition_point(|case| case.decided_at < test_from);
    let (earlier, test) = open.split_at(at);
    let mut held_out = groups_in(test);
    if let Some(live) = census {
        held_out.extend(live.groups_since(test_from));
    }
    let available = earlier
        .iter()
        .rev()
        .copied()
        .filter(|case| case.known_at <= test_from && !held_out.contains(&case.group));
    let calibration_from = if census.is_some() {
        test_from - width
    } else {
        start_with_enough(available, test_from, span, Minimum::calibration(policy))
    };
    let at = earlier.partition_point(|case| case.decided_at < calibration_from);
    let (train, candidates) = earlier.split_at(at);
    let mut left_out = LeftOut::default();
    let mut calibration = placed(candidates, &held_out, test_from, &mut left_out);
    held_out.extend(candidates.iter().map(|case| case.group));
    if let Some(live) = census {
        held_out.extend(live.groups_since(calibration_from));
    }
    let mut train = placed(train, &held_out, calibration_from, &mut left_out);
    lend_newest(&mut train, &mut calibration, policy.class_examples());
    held_out.extend(groups_in(&calibration));
    add_observations(
        notes,
        &held_out,
        calibration_from,
        &mut train,
        &mut left_out,
    );
    let first = train.first().map_or(first, |c| c.decided_at.min(first));
    Some(Split {
        census,
        windows: Windows {
            from: first,
            calibration_from,
            test_from,
            to: last,
            whole_weeks: span >= Duration::days(SHORT_HISTORY_DAYS),
        },
        train,
        calibration,
        test: test.to_vec(),
        reserved,
        left_out,
    })
}

fn still_trains(train: &[&Case], without: usize, enough: usize) -> bool {
    let rest = || train.iter().filter(|case| case.group != without);
    if rest().any(|case| case.inputs.is_ranked()) {
        return rest().count() >= 2 * enough;
    }
    let mut answers: BTreeMap<&str, usize> = BTreeMap::new();
    for case in rest() {
        *answers.entry(&case.target).or_default() += 1;
    }
    answers.values().filter(|cases| **cases >= enough).count() >= 2
}

fn lend_newest<'a>(train: &mut Vec<&'a Case>, calibration: &mut Vec<&'a Case>, enough: usize) {
    if calibration.len() >= enough {
        return;
    }
    let mut may_lend = train.len() / LENT_ONE_IN;
    let mut seen = BTreeSet::new();
    let newest_first: Vec<usize> = train
        .iter()
        .rev()
        .map(|case| case.group)
        .filter(|group| seen.insert(*group))
        .collect();
    for group in newest_first {
        if calibration.len() >= CALIBRATION_WANTED || may_lend == 0 {
            break;
        }
        let cases = train.iter().filter(|case| case.group == group).count();
        if cases <= may_lend && still_trains(train, group, enough) {
            calibration.extend(train.extract_if(.., |case| case.group == group));
            may_lend -= cases;
        }
    }
    calibration.sort_by_key(|case| (case.decided_at, case.id));
}

fn add_observations<'a>(
    notes: Vec<&'a Case>,
    held_out: &BTreeSet<usize>,
    cutoff: DateTime<Utc>,
    train: &mut Vec<&'a Case>,
    left_out: &mut LeftOut,
) {
    if notes.is_empty() {
        return;
    }
    let earlier: Vec<_> = notes
        .iter()
        .copied()
        .filter(|case| !case.reserved && case.decided_at < cutoff)
        .collect();
    left_out.training_only = notes.len() - earlier.len();
    train.extend(placed(&earlier, held_out, cutoff, left_out));
    train.sort_by_key(|case| (case.decided_at, case.id));
}

fn placed<'a>(
    earlier: &[&'a Case],
    held_out: &BTreeSet<usize>,
    cutoff: DateTime<Utc>,
    left_out: &mut LeftOut,
) -> Vec<&'a Case> {
    let mut eligible = Vec::with_capacity(earlier.len());
    for &case in earlier {
        if held_out.contains(&case.group) {
            left_out.group_in_a_later_part += 1;
        } else if case.known_at > cutoff {
            left_out.label_known_too_late += 1;
        } else {
            eligible.push(case);
        }
    }
    eligible
}

#[cfg(test)]
#[path = "split_tests.rs"]
mod tests;
