use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use super::case::{Case, groups_in};
use super::compare::cost;
use super::fit::{Fitted, log_loss, weighted};
use super::model::{Kind, Model};
use super::split::{Minimum, Split};
use super::study::{Setting, calibrated};

const DIRECT: (&str, i32) = ("turn_outcomes_v1", 1);
const SETTLED: (&str, i32) = ("turn_receipts_v1", 1);
const INDIRECT: (&str, i32) = ("turn_outcomes_read_v1", 1);
const DIRECT_WEIGHT: f64 = 4.0;
const MIN_GROUPS_PER_ANSWER: usize = 3;

fn source(case: &Case) -> (&str, i32) {
    (&case.source, case.source_version)
}

fn weight(case: &Case) -> f64 {
    if source(case) == DIRECT {
        DIRECT_WEIGHT
    } else {
        1.0
    }
}

fn direct<'a>(cases: &[&'a Case]) -> Vec<&'a Case> {
    cases
        .iter()
        .copied()
        .filter(|case| source(case) == DIRECT)
        .collect()
}

type Live<'a> = HashSet<(i64, usize, &'a str)>;

fn live<'a>(split: &Split<'a>, test: bool) -> Live<'a> {
    let window = &split.windows;
    split
        .census
        .into_iter()
        .flat_map(|census| census.items.iter().zip(&census.groups))
        .filter(|(item, _)| {
            item.yes_no
                && item.first_asked_at >= window.calibration_from
                && (item.first_asked_at >= window.test_from) == test
        })
        .filter_map(|(item, group)| Some((item.example_id?, *group, item.item_key.as_str())))
        .collect()
}

fn matched(live: &Live<'_>, case: &Case) -> bool {
    live.contains(&(case.id, case.group, case.item_key.as_str()))
}

#[derive(Serialize)]
struct Support {
    cases: usize,
    groups: usize,
    true_groups: usize,
    false_groups: usize,
    required_groups_per_answer: usize,
}

impl Support {
    fn of(cases: &[&Case], minimum: usize) -> Self {
        let distinct = |answer: &str| {
            cases
                .iter()
                .filter(|case| case.target == answer)
                .map(|case| case.group)
                .collect::<BTreeSet<_>>()
                .len()
        };
        Self {
            cases: cases.len(),
            groups: groups_in(cases).len(),
            true_groups: distinct("true"),
            false_groups: distinct("false"),
            required_groups_per_answer: minimum.max(MIN_GROUPS_PER_ANSWER),
        }
    }

    fn enough(&self) -> bool {
        self.true_groups.min(self.false_groups) >= self.required_groups_per_answer
    }
}

#[derive(Default, Serialize)]
pub(super) struct Score {
    pub(super) log_loss: f64,
    answered: usize,
    cost: f64,
    decided_cost: f64,
    right: usize,
    protected_right: BTreeMap<String, usize>,
    decided: usize,
    decided_right: usize,
    forbidden: usize,
    applied: usize,
    applied_right: usize,
    applied_protected_right: BTreeMap<String, usize>,
    applied_cost: f64,
}

impl Score {
    pub(super) fn of(cases: &[&Case], model: &Model, setting: &Setting<'_>) -> Self {
        let mut score = Self {
            log_loss: log_loss(model, cases),
            ..Self::default()
        };
        let policy = setting.policy;
        for case in cases {
            let kind = case.answer_kind();
            let protected = policy.names_as_protected(kind);
            if let Some(told) = model.tell(&case.inputs) {
                score.answered += 1;
                score.cost += cost(&policy.error_costs, &case.target, &told.answer);
                let correct = told.answer == case.target;
                score.right += usize::from(correct);
                if correct && protected {
                    *score.protected_right.entry(kind.to_owned()).or_default() += 1;
                }
            }
            if let Some(answer) = setting.reader.decided(model, case) {
                score.decided += 1;
                score.decided_cost += cost(&policy.error_costs, &case.target, &answer);
                score.decided_right += usize::from(answer == case.target);
                score.forbidden +=
                    usize::from(policy.never_allowed(&case.target, &answer).is_some());
            }
            if let Some(answer) = setting.reader.applied(model, case) {
                score.applied += 1;
                score.applied_cost += cost(&policy.error_costs, &case.target, &answer);
                if answer == case.target {
                    score.applied_right += 1;
                    if protected {
                        *score
                            .applied_protected_right
                            .entry(kind.to_owned())
                            .or_default() += 1;
                    }
                }
            }
        }
        score
    }

    pub(super) fn no_more_errors(&self, ordinary: &Self) -> bool {
        self.retains(ordinary)
            && self.answered >= ordinary.answered
            && self.answered - self.right <= ordinary.answered - ordinary.right
            && self.cost <= ordinary.cost
            && self.decided_cost <= ordinary.decided_cost
            && self.decided - self.decided_right <= ordinary.decided - ordinary.decided_right
            && self.applied - self.applied_right <= ordinary.applied - ordinary.applied_right
    }

    fn retains(&self, ordinary: &Self) -> bool {
        let kept = |before: &BTreeMap<String, usize>, after: &BTreeMap<String, usize>| {
            before
                .iter()
                .all(|(answer, count)| after.get(answer) >= Some(count))
        };
        self.log_loss <= ordinary.log_loss
            && self.right >= ordinary.right
            && kept(&ordinary.protected_right, &self.protected_right)
            && self.decided >= ordinary.decided
            && self.decided_right >= ordinary.decided_right
            && self.forbidden == 0
            && self.applied >= ordinary.applied
            && self.applied_right >= ordinary.applied_right
            && kept(
                &ordinary.applied_protected_right,
                &self.applied_protected_right,
            )
            && self.applied_cost <= ordinary.applied_cost
    }
}

#[derive(Serialize)]
struct Scores {
    cases: usize,
    groups: usize,
    ordinary: Option<Score>,
    focused: Option<Score>,
}

impl Scores {
    fn of(
        cases: &[&Case],
        ordinary: &Model,
        focused: Option<&Fitted>,
        setting: &Setting<'_>,
    ) -> Self {
        let score = |model| (!cases.is_empty()).then(|| Score::of(cases, model, setting));
        Self {
            cases: cases.len(),
            groups: groups_in(cases).len(),
            ordinary: score(ordinary),
            focused: focused.and_then(|fit| score(&fit.model)),
        }
    }

    fn retains(&self) -> bool {
        self.cases == 0
            || self
                .ordinary
                .as_ref()
                .zip(self.focused.as_ref())
                .is_some_and(|(ordinary, focused)| focused.retains(ordinary))
    }

    fn improves(&self) -> bool {
        self.ordinary
            .as_ref()
            .zip(self.focused.as_ref())
            .is_some_and(|(ordinary, focused)| focused.log_loss < ordinary.log_loss)
    }
}

pub(super) struct Trial {
    focused: Option<Fitted>,
    selected: bool,
    report: Value,
}

fn choose(
    ordinary: &Fitted,
    train: &[&Case],
    calibration: &[&Case],
    asked: &Live<'_>,
    setting: &Setting<'_>,
) -> Trial {
    let model = &ordinary.model;
    let policy = setting.policy;
    let eligible: Vec<_> = train
        .iter()
        .copied()
        .filter(|case| model.tell(&case.inputs).is_some())
        .collect();
    let verified: Vec<_> = direct(calibration)
        .into_iter()
        .filter(|case| model.tell(&case.inputs).is_some())
        .collect();
    let live: Vec<_> = verified
        .iter()
        .copied()
        .filter(|case| matched(asked, case))
        .collect();
    let training = Support::of(&direct(&eligible), policy.class_examples());
    let support = Support::of(&verified, policy.proving_cases());
    let missing = Minimum::calibration(policy).missing(support.cases, support.groups);
    let supported = training.enough() && support.enough() && missing == 0;
    let focused = supported
        .then(|| weighted(model, &eligible, &verified, weight))
        .flatten()
        .map(|mut fit| {
            fit.calibration_log_loss = log_loss(&fit.model, calibration);
            calibrated(fit, calibration, setting)
        });
    let scores = |cases: &[&Case]| Scores::of(cases, model, focused.as_ref(), setting);
    let open = scores(&verified);
    let asked = scores(&live);
    let overall = scores(calibration);
    let (selected, reason) = if !supported {
        (false, "insufficient_verified_support")
    } else if focused.is_none() {
        (false, "fit_unavailable")
    } else if !open.improves() {
        (false, "no_verified_log_loss_gain")
    } else if !open.retains() || !asked.retains() || !overall.retains() {
        (false, "calibration_regression")
    } else {
        (true, "lower_verified_log_loss")
    };
    let report = json!({
        "winner": if selected { "focused" } else { "ordinary" },
        "reason": reason,
        "method": "weighted_l2_logistic",
        "verified_source": DIRECT,
        "verified_weight": DIRECT_WEIGHT,
        "auxiliary_weight": 1,
        "train_verified": training,
        "train_auxiliary": eligible.len() - training.cases,
        "calibration_verified": support,
        "calibration_missing_overall": missing,
        "calibration": { "verified": open, "asked_verified": asked, "overall": overall },
        "ordinary_pull": ordinary.pull,
        "focused_pull": focused.as_ref().map(|fit| fit.pull),
    });
    Trial {
        focused,
        selected,
        report,
    }
}

impl Trial {
    pub(super) fn run(
        ordinary: &Fitted,
        split: &Split<'_>,
        calibration: &[&Case],
        setting: &Setting<'_>,
    ) -> Option<Self> {
        if ordinary.model.kind != Kind::YesNo
            || !split
                .train
                .iter()
                .chain(calibration)
                .any(|case| matches!(source(case), DIRECT | SETTLED | INDIRECT))
        {
            return None;
        }
        Some(choose(
            ordinary,
            &split.train,
            calibration,
            &live(split, false),
            setting,
        ))
    }

    pub(super) fn finish(
        mut self,
        ordinary: Fitted,
        split: &Split<'_>,
        setting: &Setting<'_>,
    ) -> (Fitted, Value) {
        let asked = live(split, true);
        let mut live = Vec::new();
        let mut historical = Vec::new();
        let mut settled = Vec::new();
        let mut indirect = Vec::new();
        let mut others = Vec::new();
        for &case in &split.test {
            match source(case) {
                DIRECT if matched(&asked, case) => live.push(case),
                DIRECT => historical.push(case),
                SETTLED => settled.push(case),
                INDIRECT => indirect.push(case),
                _ => others.push(case),
            }
        }
        let score =
            |cases: &[&Case]| Scores::of(cases, &ordinary.model, self.focused.as_ref(), setting);
        self.report["held_out"] = json!({
            "asked_verified": score(&live),
            "other_verified": score(&historical),
            "already_settled": score(&settled),
            "indirect": score(&indirect),
            "other": score(&others),
        });
        let winner = self.focused.filter(|_| self.selected).unwrap_or(ordinary);
        (winner, self.report)
    }
}

#[cfg(test)]
#[path = "population_fit_tests.rs"]
mod tests;
