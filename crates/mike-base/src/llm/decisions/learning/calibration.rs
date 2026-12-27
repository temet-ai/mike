use serde_json::{Value, json};

use super::benchmark::unavailable;
use super::case::{Case, groups_in};
use super::figures::alone;
use super::model::Model;
use super::policy::Policy;
use super::reading::Reader;
use super::split::{Minimum, Split};

pub struct Calibration<'a> {
    pub cases: Vec<&'a Case>,
    pub missing: usize,
    left_out: usize,
}

impl<'a> Calibration<'a> {
    pub fn of(split: &Split<'a>, policy: &Policy) -> Self {
        let whole = whole_point(&split.calibration);
        let missing = Minimum::calibration(policy).missing(whole.len(), groups_in(&whole).len());
        if missing > 0 {
            return Self {
                cases: split.calibration.clone(),
                missing,
                left_out: 0,
            };
        }
        Self {
            left_out: split.calibration.len() - whole.len(),
            cases: whole,
            missing,
        }
    }

    pub fn required_for(&self, split: &Split<'_>, policy: &Policy) -> usize {
        if split.census.is_some() {
            Minimum::calibration(policy).missing(self.cases.len(), groups_in(&self.cases).len())
        } else {
            self.missing
        }
    }

    pub fn metrics(&self, test: &[&Case], reader: Reader, model: &Model) -> Value {
        let part: Vec<&Case> = test
            .iter()
            .filter(|case| !case.whole_point)
            .copied()
            .collect();
        let shown = |cases: &[&Case]| {
            if cases.is_empty() {
                unavailable("no such test case")
            } else {
                let mut shown = alone(cases, reader, model);
                shown["measured"] = true.into();
                shown
            }
        };
        json!({
            "chosen_on": self.cases.len(),
            "chosen_on_cases_that_stand_for_the_point": self.missing == 0,
            "hard_or_partial_cases_left_out": self.left_out,
            "on_cases_that_stand_for_the_point": shown(&whole_point(test)),
            "on_hard_or_partial_cases": shown(&part),
        })
    }
}

pub fn whole_point<'a>(cases: &[&'a Case]) -> Vec<&'a Case> {
    cases
        .iter()
        .filter(|case| case.whole_point)
        .copied()
        .collect()
}
