use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::calibration::Calibration;
use super::case::{Case, Cases, groups_in};
use super::compare::{Comparison, Pair, compare, doubt_after};
use super::fit::fit;
use super::model::Model;
use super::policy::Policy;
use super::reading::Reader;
use super::split::Split;
use super::split::Windows;
use super::study::{Setting, Study, missing_to_train, seed_of};

pub const LEAST_KEYS: usize = 5;
const PARTS: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Known {
    pub id: i64,
    pub project: Option<i64>,
    pub lesson: Option<i64>,
    pub catalog: Option<String>,
    pub jev: Option<String>,
    pub jev_disagrees: bool,
    pub jev_at_another_moment: bool,
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Draw {
    pub asked_at: DateTime<Utc>,
    pub state: String,
}

#[derive(Debug, Clone, Default)]
pub struct AllKnown {
    by_example: HashMap<i64, Known>,
    draws: Vec<Draw>,
    family_of: HashMap<i64, i64>,
}

fn families(rewrites: &[(i64, i64)]) -> HashMap<i64, i64> {
    let mut family_of: HashMap<i64, i64> = HashMap::new();
    for (newer, older) in rewrites {
        let one = *family_of.entry(*newer).or_insert(*newer);
        let other = *family_of.entry(*older).or_insert(*older);
        let (kept, gone) = (one.min(other), one.max(other));
        for family in family_of.values_mut().filter(|family| **family == gone) {
            *family = kept;
        }
    }
    family_of
}

impl AllKnown {
    pub fn new(known: Vec<Known>, rewrites: &[(i64, i64)], draws: Vec<Draw>) -> Self {
        Self {
            by_example: known.into_iter().map(|one| (one.id, one)).collect(),
            family_of: families(rewrites),
            draws,
        }
    }

    fn draws(&self, windows: &Windows) -> Value {
        let shown = |from: DateTime<Utc>, to: DateTime<Utc>| {
            let mut states: BTreeMap<&str, usize> = BTreeMap::new();
            let within = |draw: &&Draw| draw.asked_at >= from && draw.asked_at <= to;
            for draw in self.draws.iter().filter(within) {
                *states.entry(&draw.state).or_default() += 1;
            }
            if states.is_empty() {
                unavailable("nothing was drawn at random for the operator in these weeks")
            } else {
                json!({"measured": true, "by_state": states})
            }
        };
        json!({
            "calibration": shown(windows.calibration_from, windows.test_from),
            "test": shown(windows.test_from, windows.to),
        })
    }

    pub fn known(&self, example: i64) -> Option<&Known> {
        self.by_example.get(&example)
    }

    fn of(&self, case: &Case) -> Option<&Known> {
        self.known(case.id)
    }

    fn project(&self, case: &Case) -> Option<String> {
        self.of(case)?.project.map(|id| id.to_string())
    }

    fn lesson_family(&self, case: &Case) -> Option<String> {
        let lesson = self.of(case)?.lesson?;
        let family = self.family_of.get(&lesson).copied().unwrap_or(lesson);
        Some(family.to_string())
    }

    fn catalog(&self, case: &Case) -> Option<String> {
        self.of(case)?.catalog.clone()
    }
}

pub fn unavailable(why: impl Into<String>) -> Value {
    json!({"measured": false, "why": why.into()})
}

pub fn measured(comparison: Option<&Comparison>, why_not: &str) -> Value {
    let Some(comparison) = comparison.filter(|comparison| comparison.pairs > 0) else {
        return unavailable(why_not);
    };
    let mut shown = json!(comparison);
    shown["measured"] = true.into();
    shown
}

struct Bench<'a> {
    split: &'a Split<'a>,
    setting: &'a Setting<'a>,
    model: &'a Model,
    seed: u64,
}

struct Keyed<'a> {
    train: Vec<(String, &'a Case)>,
    calibration: Vec<(String, &'a Case)>,
    test: BTreeMap<String, Vec<&'a Case>>,
    trained_without_a_key: usize,
    tested_without_a_key: usize,
}

type KeyOf<'k> = &'k dyn Fn(&Case) -> Option<String>;

fn with_keys<'a>(cases: &[&'a Case], key_of: KeyOf<'_>) -> Vec<(String, &'a Case)> {
    cases
        .iter()
        .filter_map(|case| Some((key_of(case)?, *case)))
        .collect()
}

fn keyed<'a>(split: &Split<'a>, policy: &Policy, key_of: KeyOf<'_>) -> Keyed<'a> {
    let before_the_test = Calibration::of(split, policy).cases;
    let train = with_keys(&split.train, key_of);
    let calibration = with_keys(&before_the_test, key_of);
    let tested = with_keys(&split.test, key_of);
    let fitted_on = split.train.len() + before_the_test.len();
    let mut keyed = Keyed {
        trained_without_a_key: fitted_on - train.len() - calibration.len(),
        tested_without_a_key: split.test.len() - tested.len(),
        train,
        calibration,
        test: BTreeMap::new(),
    };
    for (key, case) in tested {
        keyed.test.entry(key).or_default().push(case);
    }
    keyed
}

fn parts<'k>(test: &'k BTreeMap<String, Vec<&Case>>) -> Vec<BTreeSet<&'k str>> {
    let mut keys: Vec<(&str, usize)> = test
        .iter()
        .map(|(key, cases)| (key.as_str(), cases.len()))
        .collect();
    keys.sort_by(|(one, a), (other, b)| b.cmp(a).then(one.cmp(other)));
    let mut parts = vec![BTreeSet::new(); PARTS.min(keys.len())];
    let count = parts.len().max(1);
    for (at, (key, _)) in keys.into_iter().enumerate() {
        parts[at % count].insert(key);
    }
    parts
}

fn without<'a>(cases: &[(String, &'a Case)], held_out: &BTreeSet<&str>) -> Vec<&'a Case> {
    cases
        .iter()
        .filter(|(key, _)| !held_out.contains(key.as_str()))
        .map(|(_, case)| *case)
        .collect()
}

fn pair(case: &Case, before: Option<String>, after: Option<String>) -> Pair {
    Pair {
        group: case.group,
        target: case.target.clone(),
        kind: case.answer_kind().to_owned(),
        before,
        after,
    }
}

impl Bench<'_> {
    fn says(&self, model: &Model, case: &Case) -> Option<String> {
        self.setting
            .reader
            .read(model, case)
            .map(|read| read.answer)
    }

    fn compared(&self, pairs: &[Pair]) -> Comparison {
        let doubt = doubt_after(self.setting.looks);
        compare(pairs, &self.setting.policy.error_costs, doubt, self.seed)
    }

    fn fitted_without(
        &self,
        keyed: &Keyed<'_>,
        held_out: &BTreeSet<&str>,
    ) -> Result<Model, String> {
        let train = without(&keyed.train, held_out);
        let calibration = without(&keyed.calibration, held_out);
        let missing = missing_to_train(&train, &calibration, self.setting.policy);
        if !missing.is_empty() {
            return Err(missing.join("; "));
        }
        fit(&train, &calibration)
            .map(|fitted| fitted.model)
            .ok_or_else(|| "an input that differs between the cases".to_owned())
    }

    fn unseen(&self, what: &str, key_of: KeyOf<'_>) -> Value {
        let keyed = keyed(self.split, self.setting.policy, key_of);
        let tested: Vec<&Case> = keyed.test.values().flatten().copied().collect();
        let groups = groups_in(&tested).len();
        let wanted = self.setting.policy.test_groups();
        let mut shown = if tested.is_empty() {
            unavailable(format!("no test case says which {what} it is about"))
        } else if keyed.test.len() < LEAST_KEYS {
            unavailable(format!(
                "the test cases are about {} different {what}, and {LEAST_KEYS} are needed",
                keyed.test.len()
            ))
        } else if groups < wanted {
            unavailable(format!(
                "only {groups} of the {wanted} separate groups needed say which {what} they are about"
            ))
        } else {
            self.each_held_out(what, &keyed).unwrap_or_else(unavailable)
        };
        shown["different"] = keyed.test.len().into();
        shown["test_cases"] = tested.len().into();
        shown["test_cases_that_do_not_say"] = keyed.tested_without_a_key.into();
        shown["training_cases_that_do_not_say"] = keyed.trained_without_a_key.into();
        shown
    }

    fn each_held_out(&self, what: &str, keyed: &Keyed<'_>) -> Result<Value, String> {
        let too_little = |missing: String| {
            format!(
                "without the {what} held out there is too little to learn from: it needs {missing}"
            )
        };
        let refitted;
        let having_seen = if keyed.trained_without_a_key == 0 {
            self.model
        } else {
            refitted = self
                .fitted_without(keyed, &BTreeSet::new())
                .map_err(too_little)?;
            &refitted
        };
        let learned_from: BTreeSet<&str> = keyed
            .train
            .iter()
            .chain(&keyed.calibration)
            .map(|(key, _)| key.as_str())
            .collect();
        let (mut seen, mut today, mut fits) = (Vec::new(), Vec::new(), 0);
        for held_out in parts(&keyed.test) {
            let fresh;
            let unseen = if held_out.is_disjoint(&learned_from) {
                having_seen
            } else {
                fits += 1;
                fresh = self.fitted_without(keyed, &held_out).map_err(too_little)?;
                &fresh
            };
            for case in held_out
                .iter()
                .filter_map(|key| keyed.test.get(*key))
                .flatten()
            {
                let after = self.says(unseen, case);
                seen.push(pair(case, self.says(having_seen, case), after.clone()));
                today.push(pair(case, case.incumbent.clone(), after));
            }
        }
        let known_before = keyed
            .test
            .keys()
            .filter(|key| learned_from.contains(key.as_str()))
            .count();
        Ok(json!({
            "measured": true,
            "also_in_training": known_before,
            "fits": fits,
            "against_having_seen_them": self.compared(&seen),
            "against_today": measured(
                Some(&self.compared(&today)),
                "no test case has an answer of today",
            ),
        }))
    }

    fn jev(&self, known: &AllKnown) -> Value {
        if matches!(self.setting.reader, Reader::WholeCall(_)) {
            return unavailable(
                "the caller reads all answers of a call together, and a stored answer is about one question",
            );
        }
        let test = &self.split.test;
        let count = |is: fn(&Known) -> bool| {
            test.iter()
                .filter(|case| known.of(case).is_some_and(is))
                .count()
        };
        let pairs: Vec<Pair> = test
            .iter()
            .filter_map(|case| {
                let stored = known.of(case)?.jev.clone()?;
                let said = self.model.tell(&case.inputs)?.answer;
                Some(pair(case, Some(stored), Some(said)))
            })
            .collect();
        let compared = self.compared(&pairs);
        let mut shown = measured(
            Some(&compared),
            "no test case has an answer of Jev that was stored for the same item, question set and moment",
        );
        shown["test_cases"] = test.len().into();
        shown["with_a_stored_answer"] = pairs.len().into();
        shown["answered_at_another_moment"] = count(|one| one.jev_at_another_moment).into();
        shown["stored_answers_disagree"] = count(|one| one.jev_disagrees).into();
        shown["enough_groups"] = (compared.groups >= self.setting.policy.test_groups()).into();
        shown
    }
}

fn nothing(why: &str) -> Value {
    json!({
        "unseen": {
            "project": unavailable(why),
            "lesson_family": unavailable(why),
            "catalog": unavailable(why),
        },
        "jev": unavailable(why),
        "random_draws": unavailable(why),
    })
}

fn benchmarks(
    cases: &Cases,
    setting: &Setting<'_>,
    study: &Study,
    known: &Result<AllKnown, String>,
) -> Value {
    let known = match known {
        Ok(known) => known,
        Err(why) => return nothing(why),
    };
    let split = super::split::for_study(cases, setting.policy);
    let (Some(split), Some(model)) = (split, &study.model) else {
        return nothing("no model was fitted");
    };
    let bench = Bench {
        split: &split,
        setting,
        model,
        seed: seed_of(&study.manifest_digest),
    };
    json!({
        "unseen": {
            "project": bench.unseen("project", &|case| known.project(case)),
            "lesson_family": bench.unseen("lesson family", &|case| known.lesson_family(case)),
            "catalog": bench.unseen("list of options", &|case| known.catalog(case)),
        },
        "jev": bench.jev(known),
        "random_draws": known.draws(&split.windows),
    })
}

pub fn add_benchmarks(
    cases: &Cases,
    setting: &Setting<'_>,
    known: &Result<AllKnown, String>,
    study: &mut Study,
) {
    study.metrics["benchmarks"] = benchmarks(cases, setting, study, known);
}
