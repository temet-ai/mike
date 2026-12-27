use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::benchmark::measured;
use super::calibration::{Calibration, whole_point};
use super::case::{Case, Cases, Inputs, groups_in};
use super::compare::{Comparison, Pair, compare, doubt_after};
use super::draw::wanted;
use super::figures::{against_rule, alone, curve, never_allowed, pairs, slowest_micros};
use super::fit::Fitted;
use super::floor::decides_from;
use super::model::{FORMAT, Kind, Model};
use super::offered::Offered;
use super::policy::Policy;
use super::reading::Reader;
use super::simple::{best_simple_rule, commonest_answer};
use super::split::{Split, split};

const FLAWLESS_FROM: usize = 50;
pub(super) const MOST_MICROS: u64 = 5_000;
pub(super) const LEAST_COVERAGE_FOR_SPEED: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Better,
    Faster,
    Kept,
    Insufficient,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Study {
    pub manifest_digest: String,
    pub train_ids: Vec<i64>,
    pub calibration_ids: Vec<i64>,
    pub test_ids: Vec<i64>,
    pub reserved_ids: Vec<i64>,
    pub windows: Value,
    pub counts: Value,
    pub metrics: Value,
    pub decision: Decision,
    pub reason: String,
    pub model: Option<Model>,
}

pub struct Setting<'a> {
    pub policy: &'a Policy,
    pub reader: Reader,
    pub in_force: Option<&'a Model>,
    pub looks: usize,
}

fn ids(cases: &[&Case]) -> Vec<i64> {
    cases.iter().map(|case| case.id).collect()
}

fn by_answer(cases: &[&Case]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for case in cases {
        *counts.entry(case.answer_kind().to_owned()).or_default() += 1;
    }
    counts
}

fn part_counts(cases: &[&Case]) -> Value {
    json!({
        "cases": cases.len(),
        "groups": groups_in(cases).len(),
        "answered_before": cases.iter().filter(|case| case.incumbent.is_some()).count(),
        "answered_by": cases.iter().filter_map(|case| case.answerer.as_deref()).collect::<BTreeSet<_>>(),
        "by_answer": by_answer(cases),
    })
}

fn counts(cases: &Cases, split: &Split<'_>) -> Value {
    let mut counts = json!({
        "groups": groups_in(&cases.usable.iter().collect::<Vec<_>>()).len(),
        "train": part_counts(&split.train),
        "calibration": part_counts(&split.calibration),
        "test": part_counts(&split.test),
        "reserved": part_counts(&split.reserved),
        "left_out": split.left_out,
        "conflicting": cases.conflicting,
        "unreadable": cases.unreadable,
        "writers": cases.writers,
        "sources": cases.sources,
    });
    if !cases.ineligible.is_empty() {
        counts["ineligible"] = json!(cases.ineligible);
    }
    counts
}

fn manifest_line(part: usize, case: &Case) -> Value {
    let inputs = match &case.inputs {
        Inputs::Plain(named) => json!(named),
        Inputs::PerOption(options) => json!(options),
    };
    json!([
        part,
        case.id,
        case.source,
        case.source_version,
        case.group_name,
        case.decided_at.timestamp_micros(),
        case.known_at.timestamp_micros(),
        case.target,
        case.incumbent,
        case.answerer,
        case.whole_point,
        inputs,
        case.offered.shown(),
    ])
}

pub fn manifest_digest(split: &Split<'_>, policy: &Policy) -> String {
    let mut digest = Sha256::new();
    digest.update(format!(
        "{FORMAT}:{}",
        serde_json::to_string(policy).unwrap_or_default()
    ));
    let parts = [
        &split.train,
        &split.calibration,
        &split.test,
        &split.reserved,
    ];
    for (part, cases) in parts.into_iter().enumerate() {
        for case in cases {
            digest.update(format!("\n{}", manifest_line(part, case)));
        }
    }
    hex::encode(digest.finalize())
}

pub(super) fn seed_of(digest: &str) -> u64 {
    digest
        .get(..16)
        .and_then(|start| u64::from_str_radix(start, 16).ok())
        .unwrap_or(FORMAT.unsigned_abs().into())
}

pub(super) fn missing_to_train(
    train: &[&Case],
    calibration: &[&Case],
    policy: &Policy,
) -> Vec<String> {
    let mut missing = Vec::new();
    let enough = policy.class_examples();
    let ranked = train.iter().any(|case| case.inputs.is_ranked());
    let classes = by_answer(train);
    let filled = classes.values().filter(|count| **count >= enough).count();
    if ranked && train.len() < 2 * enough {
        missing.push(format!(
            "{} more cases to train on",
            2 * enough - train.len()
        ));
    } else if !ranked && filled < 2 {
        let listed: Vec<String> = classes.iter().map(|(a, n)| format!("{a}: {n}")).collect();
        missing.push(format!(
            "at least {enough} cases to train on for two different answers (now {})",
            if listed.is_empty() {
                "none".to_owned()
            } else {
                listed.join(", ")
            }
        ));
    }
    if calibration.len() < enough {
        missing.push(format!(
            "{} more cases in the weeks before the test",
            enough - calibration.len()
        ));
    }
    missing
}

fn missing_evidence(split: &Split<'_>, policy: &Policy) -> Vec<String> {
    let mut missing = missing_to_train(&split.train, &split.calibration, policy);
    let groups = groups_in(&split.test).len();
    if groups < policy.test_groups() {
        missing.push(format!(
            "{} more separate groups in the newest weeks",
            policy.test_groups() - groups
        ));
    }
    missing
}

struct Figures {
    compared: Comparison,
    on_part_of_the_point: Comparison,
    commonest: Option<Comparison>,
    commonest_on_the_whole_point: Option<Comparison>,
    calibration_cases_missing: usize,
    reserved: Comparison,
    micros: u64,
    coverage: f64,
    lost_answers: usize,
    try_speed: bool,
    is_flawless: bool,
    never_allowed: Option<String>,
    unproven: Vec<String>,
}

fn judged(figures: &mut Figures, setting: &Setting<'_>) -> (Decision, String) {
    let compared = &figures.compared;
    let policy = setting.policy;
    if compared.groups < policy.test_groups() {
        let mut reason = format!(
            "only {} of the {} groups needed have an answer of today to compare with",
            compared.groups,
            policy.test_groups()
        );
        let partly = figures.on_part_of_the_point.pairs;
        if partly > 0 {
            reason.push_str(&format!(
                "; {partly} more cases come from sources that prove only part of what is asked"
            ));
        }
        return (Decision::Kept, reason);
    }
    if let Some(reason) = veto(figures, policy) {
        return (Decision::Kept, reason);
    }
    let range = format!(
        "{:+.1} points right by cost, {:.1}% interval {:+.1} to {:+.1}, on {} cases of {} groups",
        compared.gain * 100.0,
        compared.certainty * 100.0,
        compared.gain_low * 100.0,
        compared.gain_high * 100.0,
        compared.pairs,
        compared.groups
    );
    let lucky = compared.chance_of_luck > (1.0 - compared.certainty) / 2.0;
    if compared.gain_low > policy.min_gain && !lucky {
        return (Decision::Better, range);
    }
    figures.try_speed = policy.speed_margin.is_some_and(|margin| {
        setting.in_force.is_none()
            && figures.coverage >= LEAST_COVERAGE_FOR_SPEED
            && compared.gain_low >= -margin
    });
    if figures.try_speed {
        return (
            Decision::Kept,
            format!("needs comparable timing measurements, {range}"),
        );
    }
    (
        Decision::Kept,
        format!(
            "not shown to be better by {:.1} points: {range}",
            policy.min_gain * 100.0
        ),
    )
}

fn veto(figures: &Figures, policy: &Policy) -> Option<String> {
    if let Some(mistake) = &figures.never_allowed {
        return Some(format!("in a test case {mistake}"));
    }
    if figures.calibration_cases_missing > 0 {
        return Some(format!(
            "its chances were not measured on enough cases that stand for everything the point is asked: \
             {} more are needed in the weeks before the test",
            figures.calibration_cases_missing
        ));
    }
    if !figures.unproven.is_empty() {
        return Some(format!(
            "the test has too few cases to show how it does where the right answer is {}",
            figures.unproven.join(", ")
        ));
    }
    if figures.lost_answers > 0 {
        return Some(format!(
            "{} earlier answers have no proven replacement or fallback",
            figures.lost_answers
        ));
    }
    let worse = figures.compared.worse_answers(policy);
    if !worse.is_empty() {
        return Some(format!(
            "it is wrong more often than today where the right answer is {}",
            worse.join(", ")
        ));
    }
    let commonest = [&figures.commonest, &figures.commonest_on_the_whole_point];
    if let Some(commonest) = commonest.into_iter().flatten().find(|c| c.gain <= 0.0) {
        return Some(format!(
            "always giving the commonest answer is right as often ({} against {} of {})",
            commonest.before_right, commonest.after_right, commonest.pairs
        ));
    }
    if figures.is_flawless {
        return Some(
            "it is right in every test case, which usually means that an input shows how the label was made; \
             if that is not so, put it in force by hand"
                .to_owned(),
        );
    }
    let reserved = &figures.reserved;
    if reserved.losses > reserved.wins && reserved.pairs > 0 {
        return Some(format!(
            "on the cases kept only for testing it loses {} and wins {}",
            reserved.losses, reserved.wins
        ));
    }
    (figures.micros > MOST_MICROS).then(|| {
        format!(
            "it takes {} microseconds for an answer, {MOST_MICROS} at most",
            figures.micros
        )
    })
}

fn unproven(cases: &[&Case], policy: &Policy) -> Vec<String> {
    let enough = policy.proving_cases();
    let seen = by_answer(cases);
    policy
        .needs_proof_on()
        .into_iter()
        .map(|answer| (answer, seen.get(answer).copied().unwrap_or(0)))
        .filter(|(_, cases)| *cases < enough)
        .map(|(answer, cases)| format!("{answer} ({cases} of {enough})"))
        .collect()
}

fn never_learned(model: &Model, cases: &[&Case]) -> usize {
    cases
        .iter()
        .filter(|case| model.kind == Kind::Fixed && !model.answers.contains(&case.target))
        .count()
}

fn evaluated(
    split: &Split<'_>,
    calibration: &Calibration<'_>,
    fitted: &Fitted,
    setting: &Setting<'_>,
    seed: u64,
) -> (Figures, Value) {
    let (policy, reader, model) = (setting.policy, setting.reader, &fitted.model);
    let doubt = doubt_after(setting.looks);
    let versus = |pairs: Vec<Pair>| compare(&pairs, &policy.error_costs, doubt, seed);
    let ranked = model.kind == Kind::Ranked;
    let always = commonest_answer(&split.train).filter(|_| !ranked);
    let against_always = |cases: &[&Case]| {
        always
            .as_ref()
            .map(|rule| versus(against_rule(cases, model, rule)))
            .filter(|compared| compared.pairs > 0)
    };
    let rule = best_simple_rule(&split.train);
    let of_rule = rule
        .as_ref()
        .map(|rule| versus(against_rule(&split.test, model, rule)));
    let alone = alone(&split.test, reader, model);
    let (whole, part): (Vec<&Case>, Vec<&Case>) = split
        .test
        .iter()
        .copied()
        .partition(|case| case.whole_point);
    let effective = pairs(&whole, reader, model, setting.in_force);
    let lost_answers = effective
        .iter()
        .filter(|p| p.before.is_some() && p.after.is_none())
        .count();
    let figures = Figures {
        compared: versus(effective),
        lost_answers,
        try_speed: false,
        on_part_of_the_point: versus(pairs(&part, reader, model, setting.in_force)),
        commonest: against_always(&split.test),
        commonest_on_the_whole_point: against_always(&whole_point(&split.test)),
        calibration_cases_missing: calibration.missing,
        reserved: versus(pairs(&split.reserved, reader, model, setting.in_force)),
        micros: slowest_micros(model, &split.test),
        coverage: whole
            .iter()
            .filter(|case| reader.decided(model, case).is_some())
            .count() as f64
            / whole.len().max(1) as f64,
        never_allowed: never_allowed(&split.test, reader, model, policy)
            .or_else(|| never_allowed(&split.reserved, reader, model, policy)),
        unproven: unproven(&whole, policy),
        is_flawless: split.test.len() >= FLAWLESS_FROM && alone["right"] == split.test.len(),
    };
    let metrics = json!({
        "compared": figures.compared,
        "compared_on_part_of_the_point": figures.on_part_of_the_point,
        "model": alone,
        "commonest_answer": measured(
            figures.commonest.as_ref(),
            "every case has its own options, so no answer is the commonest",
        ),
        "simple_rule": {
            "rule": rule,
            "compared": measured(of_rule.as_ref(), "no single input tells the answers apart"),
        },
        "reserved": figures.reserved,
        "learning_curve": curve(split, &calibration.cases, model),
        "calibration": calibration.metrics(&split.test, reader, model),
        "test_cases_whose_options_are_not_known": split.test.iter().filter(|case| case.offered == Offered::NotKnown).count(),
        "test_cases_with_an_answer_never_learned": never_learned(model, &split.test),
        "pull": fitted.pull,
        "calibration_log_loss": fitted.calibration_log_loss,
        "decides_from": model.decides_from,
        "earlier_looks_at_this_test": setting.looks,
        "slowest_micros": figures.micros,
        "score_p95_us": figures.micros,
        "whole_fit_coverage": figures.coverage,
        "lost_answers": figures.lost_answers,
    });
    (figures, metrics)
}

pub struct Plan {
    pub manifest_digest: String,
    pub groups: usize,
    pub test_ids: Vec<i64>,
    pub is_enough: bool,
    pub wanted_from_today: Vec<i64>,
}

pub fn plan(cases: &Cases, policy: &Policy) -> Option<Plan> {
    let split = split(&cases.usable, policy)?;
    Some(Plan {
        manifest_digest: manifest_digest(&split, policy),
        groups: groups_in(&cases.usable.iter().collect::<Vec<_>>()).len(),
        test_ids: ids(&split.test),
        is_enough: missing_evidence(&split, policy).is_empty(),
        wanted_from_today: wanted(&split.test, &split.calibration),
    })
}

pub fn study(cases: &Cases, setting: &Setting<'_>) -> Option<Study> {
    let policy = setting.policy;
    let split = split(&cases.usable, policy)?;
    let manifest_digest = manifest_digest(&split, policy);
    let mut study = Study {
        train_ids: ids(&split.train),
        calibration_ids: ids(&split.calibration),
        test_ids: ids(&split.test),
        reserved_ids: ids(&split.reserved),
        windows: json!(split.windows),
        counts: counts(cases, &split),
        metrics: json!({}),
        decision: Decision::Insufficient,
        reason: String::new(),
        model: None,
        manifest_digest,
    };
    let missing = missing_evidence(&split, policy);
    if !missing.is_empty() {
        if let Some(curve) = super::figures::early_curve(&split) {
            study.metrics["learning_curve"] = curve.into();
        }
        study.reason = format!("needs {}", missing.join("; "));
        return Some(study);
    }
    let calibration = Calibration::of(&split, policy);
    let Some((mut fitted, dialogue)) =
        super::dialogue_fit::choose(&split.train, &calibration.cases, policy)
    else {
        study.reason = "no input differs between the cases".to_owned();
        return Some(study);
    };
    if let Some(cutoffs) = &policy.cutoffs {
        fitted.model.cutoffs = cutoffs.0.clone();
    }
    fitted.model.decides_from =
        decides_from(&fitted.model, setting.reader, &calibration.cases, policy);
    fitted.model = fitted.model.rounded();
    let seed = seed_of(&study.manifest_digest);
    let (mut figures, mut metrics) = evaluated(&split, &calibration, &fitted, setting, seed);
    (study.decision, study.reason) = judged(&mut figures, setting);
    metrics["try_speed"] = figures.try_speed.into();
    if let Some(report) = dialogue {
        metrics["context_reader"] = report;
    }
    study.metrics = metrics;
    study.model = Some(fitted.model);
    Some(study)
}
