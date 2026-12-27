use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Value, json};

use super::case::{Case, Inputs, Named, groups_in};
use super::dialogue_fit;
use super::fit::Fitted;
use super::model::Model;
use super::policy::Policy;
use super::population_fit::Score;
use super::split::{Minimum, Split};
use super::study::{Setting, calibrated};

pub(super) fn ngram(name: &str) -> bool {
    name.starts_with("ng2.") || name.starts_with("ng3.")
}

fn present(case: &Case, columns: Option<&BTreeSet<&str>>) -> bool {
    let found = |named: &Named| {
        named
            .keys()
            .any(|name| ngram(name) && columns.is_none_or(|set| set.contains(name.as_str())))
    };
    match &case.inputs {
        Inputs::Plain(named) => found(named),
        Inputs::PerOption(options) => options.values().any(found),
    }
}

fn without(case: &Case) -> Case {
    let mut copy = case.clone();
    let strip = |named: &mut Named| named.retain(|name, _| !ngram(name));
    match &mut copy.inputs {
        Inputs::Plain(named) => strip(named),
        Inputs::PerOption(options) => options.values_mut().for_each(strip),
    }
    copy
}

#[derive(Serialize)]
struct Availability {
    cases: usize,
    with_ngrams: usize,
    groups_with_ngrams: usize,
}

impl Availability {
    fn of(cases: &[&Case], model: Option<&Model>) -> Self {
        let columns: Option<BTreeSet<_>> = model.map(|model| {
            model
                .inputs
                .iter()
                .map(|input| input.name.as_str())
                .filter(|name| ngram(name))
                .collect()
        });
        let available: Vec<_> = cases
            .iter()
            .copied()
            .filter(|case| present(case, columns.as_ref()))
            .filter(|case| model.is_none_or(|model| model.tell(&case.inputs).is_some()))
            .collect();
        Self {
            cases: cases.len(),
            with_ngrams: available.len(),
            groups_with_ngrams: groups_in(&available).len(),
        }
    }

    fn enough(&self, policy: &Policy) -> bool {
        self.groups_with_ngrams >= 3
            && Minimum::calibration(policy).missing(self.with_ngrams, self.groups_with_ngrams) == 0
    }
}

pub(super) struct Variant {
    penalty: Option<Value>,
    pub(super) fitted: Fitted,
    pub(super) dialogue: Option<Value>,
}

fn fit(train: &[&Case], calibration: &[&Case], setting: &Setting<'_>) -> Option<Variant> {
    let (ordinary, dialogue) = dialogue_fit::choose(train, calibration, setting.policy)?;
    let ordinary = calibrated(ordinary, calibration, setting);
    let (fitted, penalty) = if dialogue.is_none() {
        super::word_penalty::choose(ordinary, train, calibration, setting)
    } else {
        (ordinary, None)
    };
    Some(Variant {
        penalty,
        fitted,
        dialogue,
    })
}

#[derive(Serialize)]
struct Comparison {
    availability: Availability,
    usable: Option<Availability>,
    without_ngrams: Option<Score>,
    with_ngrams: Option<Score>,
    log_loss_gain: Option<f64>,
}

impl Comparison {
    fn of(
        cases: &[&Case],
        availability: Availability,
        ordinary: Option<&Variant>,
        candidate: Option<&Variant>,
        setting: &Setting<'_>,
    ) -> Self {
        let measure = |variant: &Variant| {
            (!cases.is_empty()).then(|| Score::of(cases, &variant.fitted.model, setting))
        };
        let without_ngrams = ordinary
            .filter(|_| candidate.is_some() || availability.with_ngrams > 0)
            .and_then(measure);
        let with_ngrams = candidate.and_then(measure);
        let log_loss_gain = without_ngrams
            .as_ref()
            .zip(with_ngrams.as_ref())
            .map(|(before, after)| before.log_loss - after.log_loss);
        Self {
            availability,
            usable: candidate.map(|variant| Availability::of(cases, Some(&variant.fitted.model))),
            without_ngrams,
            with_ngrams,
            log_loss_gain,
        }
    }

    fn decision(&self, policy: &Policy) -> (bool, &'static str) {
        let (Some(before), Some(after)) = (&self.without_ngrams, &self.with_ngrams) else {
            return (false, "comparison_unavailable");
        };
        if !self.usable.as_ref().is_some_and(|held| held.enough(policy)) {
            (false, "insufficient_usable_ngrams")
        } else if after.log_loss >= before.log_loss {
            (false, "no_calibration_gain")
        } else if !after.no_more_errors(before) {
            (false, "calibration_regression")
        } else {
            (true, "lower_calibration_log_loss")
        }
    }
}

pub(super) struct Trial {
    ordinary: Option<Variant>,
    candidate: Option<Variant>,
    selected: bool,
    report: Value,
}

impl Trial {
    pub(super) fn choose(train: &[&Case], calibration: &[&Case], setting: &Setting<'_>) -> Self {
        let training = Availability::of(train, None);
        let held = Availability::of(calibration, None);
        let ordinary = if training.with_ngrams == 0 {
            fit(train, calibration, setting)
        } else {
            let plain: Vec<_> = train.iter().map(|case| without(case)).collect();
            fit(&plain.iter().collect::<Vec<_>>(), calibration, setting)
        };
        let missing = if ordinary.is_none() {
            Some("ordinary_unavailable")
        } else if !training.enough(setting.policy) {
            Some("insufficient_training_ngrams")
        } else if !held.enough(setting.policy) {
            Some("insufficient_calibration_ngrams")
        } else if !groups_in(train).is_disjoint(&groups_in(calibration)) {
            Some("overlapping_groups")
        } else {
            None
        };
        let candidate = missing
            .is_none()
            .then(|| fit(train, calibration, setting))
            .flatten()
            .filter(|variant| {
                variant
                    .fitted
                    .model
                    .inputs
                    .iter()
                    .any(|input| ngram(&input.name))
            });
        let comparison = Comparison::of(
            calibration,
            held,
            ordinary.as_ref(),
            candidate.as_ref(),
            setting,
        );
        let (selected, reason) =
            missing.map_or_else(|| comparison.decision(setting.policy), |why| (false, why));
        let report = json!({
            "selected": selected,
            "reason": reason,
            "train": training,
            "word_penalty": {
                "ordinary": ordinary.as_ref().and_then(|v| v.penalty.as_ref()),
                "candidate": candidate.as_ref().and_then(|v| v.penalty.as_ref()),
            },
            "calibration": comparison,
        });
        Self {
            ordinary,
            candidate,
            selected,
            report,
        }
    }

    pub(super) fn winner(&self) -> Option<&Fitted> {
        let variant = if self.selected {
            &self.candidate
        } else {
            &self.ordinary
        };
        variant.as_ref().map(|winner| &winner.fitted)
    }

    pub(super) fn finish(
        mut self,
        test: &[&Case],
        setting: &Setting<'_>,
    ) -> (Option<Variant>, Value) {
        let held = Comparison::of(
            test,
            Availability::of(test, None),
            self.ordinary.as_ref(),
            self.candidate.as_ref(),
            setting,
        );
        self.report["held_out"] = json!(held);
        let winner = if self.selected {
            self.candidate
        } else {
            self.ordinary
        };
        (winner, self.report)
    }
}

pub(super) fn insufficient(split: &Split<'_>) -> Value {
    json!({
        "selected": false,
        "reason": "insufficient_examples",
        "train": Availability::of(&split.train, None),
        "calibration": { "availability": Availability::of(&split.calibration, None) },
        "held_out": { "availability": Availability::of(&split.test, None) },
    })
}

#[cfg(test)]
#[path = "ngram_fit_tests.rs"]
mod tests;
