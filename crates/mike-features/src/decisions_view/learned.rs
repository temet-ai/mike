use std::cmp::Reverse;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use crate::llm::decisions::learning::policy::Policy;
use crate::llm::decisions::view::{Fit, InUse, Load, Selected, Served, Source, Terms};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Standing {
    pub selected: i64,
    pub loaded_on: Option<i64>,
    pub served: i64,
    pub active: i64,
    pub last_served_at: Option<DateTime<Utc>>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineUse {
    pub machine: String,
    pub variant: String,
    pub axis: String,
    pub loaded: Option<String>,
    pub loaded_model: Option<i64>,
    pub loaded_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub served: i64,
    pub served_model: Option<i64>,
    pub last_served_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Here {
    pub machine: Option<String>,
    pub lesson_model: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LearnedShown {
    pub switched_on: bool,
    pub selected: Vec<Selected>,
    pub machines: Vec<MachineUse>,
    pub here: Option<Here>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Requirement {
    pub variant: String,
    pub axis: String,
    pub phase: &'static str,
    pub what: &'static str,
    pub have: Option<i64>,
    pub want: Option<i64>,
    pub proof: Option<String>,
}

pub fn standing(point: &str, uses: &InUse, switched_on: bool) -> Standing {
    let selected: Vec<&Selected> = uses.selected.iter().filter(|s| s.point == point).collect();
    let served: Vec<&Served> = uses.served.iter().filter(|s| s.point == point).collect();
    let answering = |s: &&&Selected| {
        served.iter().any(|v| {
            v.served_lately > 0
                && v.variant == s.variant
                && v.axis == s.axis
                && v.model == Some(s.model)
        })
    };
    let reported = selected.iter().any(|s| s.kind != "lessons");
    let holding = uses.loads.iter().filter(|l| {
        l.point == point
            && l.status == "loaded"
            && selected.iter().any(|s| {
                Some(s.model) == l.artifact_id && s.variant == l.variant && s.axis == l.axis
            })
    });
    let mut machines: Vec<&str> = holding.map(|l| l.machine.as_str()).collect();
    machines.sort_unstable();
    machines.dedup();
    let active = selected.iter().filter(answering).count();
    Standing {
        selected: selected.len().try_into().unwrap_or(i64::MAX),
        loaded_on: reported.then(|| machines.len().try_into().unwrap_or(i64::MAX)),
        served: served.iter().map(|s| s.served).sum(),
        active: if switched_on {
            active.try_into().unwrap_or(i64::MAX)
        } else {
            0
        },
        last_served_at: served.iter().map(|s| s.last_at).max(),
        reason: selected.first().map(|s| s.reason.clone()),
    }
}

fn from_load(load: Load) -> MachineUse {
    MachineUse {
        machine: load.machine,
        variant: load.variant,
        axis: load.axis,
        loaded: Some(load.status),
        loaded_model: load.artifact_id,
        loaded_at: Some(load.at),
        error: load.error,
        served: 0,
        served_model: None,
        last_served_at: None,
    }
}

fn from_served(served: &Served) -> MachineUse {
    MachineUse {
        machine: served.machine.clone(),
        variant: served.variant.clone(),
        axis: served.axis.clone(),
        loaded: None,
        loaded_model: None,
        loaded_at: None,
        error: None,
        served: 0,
        served_model: None,
        last_served_at: None,
    }
}

fn machines(loads: Vec<Load>, served: &[Served]) -> Vec<MachineUse> {
    let mut rows: Vec<MachineUse> = loads.into_iter().map(from_load).collect();
    for given in served {
        let same = |row: &MachineUse| {
            row.machine == given.machine && row.variant == given.variant && row.axis == given.axis
        };
        let at = rows.iter().position(same).unwrap_or_else(|| {
            rows.push(from_served(given));
            rows.len() - 1
        });
        let row = &mut rows[at];
        row.served += given.served;
        if row.last_served_at.is_none_or(|last| last < given.last_at) {
            row.last_served_at = Some(given.last_at);
            row.served_model = given.model;
        }
    }
    rows.sort_by(|a, b| (&a.machine, &a.variant, &a.axis).cmp(&(&b.machine, &b.variant, &b.axis)));
    rows
}

pub fn shown(uses: InUse, switched_on: bool, here: Option<Here>) -> LearnedShown {
    LearnedShown {
        switched_on,
        machines: machines(uses.loads, &uses.served),
        selected: uses.selected,
        here,
    }
}

struct Asking<'a> {
    variant: &'a str,
    axis: &'a str,
}

impl Asking<'_> {
    fn needs(
        &self,
        (phase, what): (&'static str, &'static str),
        have: Option<i64>,
        want: Option<i64>,
    ) -> Requirement {
        Requirement {
            variant: self.variant.to_owned(),
            axis: self.axis.to_owned(),
            phase,
            what,
            have,
            want,
            proof: None,
        }
    }
}

fn at(value: &Value, path: &str) -> Option<i64> {
    value.pointer(path).and_then(Value::as_i64)
}

fn second_answer(counts: &Value) -> Option<i64> {
    let answers = counts.pointer("/train/by_answer")?.as_object()?;
    let mut counts: Vec<i64> = answers.values().filter_map(Value::as_i64).collect();
    counts.sort_unstable_by_key(|count| Reverse(*count));
    Some(counts.get(1).copied().unwrap_or(0))
}

fn shared(
    asking: &Asking<'_>,
    ranked: bool,
    fit: Option<&Fit>,
    terms: (i64, i64),
) -> [Requirement; 3] {
    let (each, groups) = terms;
    let counts = fit.map(|f| &f.counts);
    let have = |path: &str| counts.and_then(|c| at(c, path));
    let used = |part: fn(&Fit) -> Option<i32>| fit.and_then(part).map(i64::from);
    let train = if ranked {
        let what = ("train", "cases");
        asking.needs(
            what,
            have("/train/cases").or_else(|| used(|f| f.train)),
            Some(2 * each),
        )
    } else {
        let what = ("train", "cases with the second most common answer");
        asking.needs(what, counts.and_then(second_answer), Some(each))
    };
    [
        train,
        asking.needs(
            ("calibration", "cases"),
            have("/calibration/cases").or_else(|| used(|f| f.calibration)),
            Some(each),
        ),
        asking.needs(
            ("test", "separate sessions or tasks"),
            have("/test/groups"),
            Some(groups),
        ),
    ]
}

const PROOFS: [(&str, &str, &str); 4] = [
    (
        "/warm/hold",
        "applied_families",
        "sessions where a known lesson applied, to hold it back",
    ),
    (
        "/cold/hold",
        "applied_families",
        "sessions where a new lesson applied, to hold it back",
    ),
    (
        "/warm/keep",
        "drawn_families",
        "sessions sent a known lesson by the draw, to send it unasked",
    ),
    (
        "/cold/keep",
        "drawn_families",
        "sessions sent a new lesson by the draw, to send it unasked",
    ),
];
const COMPARED: [(&str, &str); 2] = [
    (
        "/warm/keep",
        "sessions sent a known lesson by choice, to compare with",
    ),
    (
        "/cold/keep",
        "sessions sent a new lesson by choice, to compare with",
    ),
];
const CHOICES: [(&str, &str); 2] = [
    (
        "/warm/chosen_on",
        "sessions where a known lesson applied, to choose the limit",
    ),
    (
        "/cold/chosen_on",
        "sessions where a new lesson applied, to choose the limit",
    ),
];

fn lessons(asking: &Asking<'_>, report: &Value) -> Vec<Requirement> {
    let have = |path: &str| at(report, path);
    let each = have("/of_each_wanted");
    let mut rows = vec![
        asking.needs(
            ("train", "lessons that applied"),
            have("/train/applied"),
            each,
        ),
        asking.needs(
            ("train", "lessons that did not apply"),
            have("/train/beside"),
            each,
        ),
        asking.needs(
            ("train", "separate sessions"),
            have("/train/families"),
            have("/families_wanted"),
        ),
    ];
    for (path, what) in CHOICES {
        if let Some(part) = report.pointer(path) {
            let (families, wanted) = (at(part, "/families"), at(part, "/wanted"));
            rows.push(asking.needs(("calibration", what), families, wanted));
        }
    }
    for (path, count, what) in PROOFS {
        let Some(check) = report.pointer(path) else {
            continue;
        };
        let wanted = at(check, &format!("/{count}_wanted"));
        rows.push(Requirement {
            proof: check["proof"].as_str().map(str::to_owned),
            ..asking.needs(("test", what), at(check, &format!("/{count}")), wanted)
        });
    }
    for (path, what) in COMPARED {
        let sent = report.pointer(path).map(|check| {
            let count = |key: &str| at(check, key);
            (count("/sent_families"), count("/sent_families_wanted"))
        });
        if let Some((have @ Some(_), want)) = sent {
            rows.push(asking.needs(("test", what), have, want));
        }
    }
    rows
}

fn is_ranked(terms: &[Terms], variant: &str, axis: &str) -> bool {
    let same = terms
        .iter()
        .find(|t| t.variant == variant && t.axis == axis);
    same.is_some_and(|t| t.ranked)
}

pub fn requirements_of(fit: &Fit, terms: &[Terms]) -> Vec<Requirement> {
    let asking = Asking {
        variant: &fit.variant,
        axis: &fit.axis,
    };
    if fit.key.starts_with("lessons:") {
        return lessons(&asking, &fit.metrics);
    }
    let usual = Policy::default();
    let term = |name: &str, usual: i32| {
        fit.policy[name]
            .as_i64()
            .unwrap_or_else(|| i64::from(usual))
    };
    let ranked = is_ranked(terms, &fit.variant, &fit.axis);
    let wanted = (
        term("min_class_examples", usual.min_class_examples),
        term("min_test_groups", usual.min_test_groups),
    );
    shared(&asking, ranked, Some(fit), wanted).into()
}

pub fn needs(fits: &[Fit], terms: &[Terms]) -> Vec<Requirement> {
    let mut seen: Vec<(&str, &str)> = Vec::new();
    let mut rows = Vec::new();
    for fit in fits {
        let question = (fit.variant.as_str(), fit.axis.as_str());
        if !seen.contains(&question) {
            seen.push(question);
            rows.extend(requirements_of(fit, terms));
        }
    }
    let usual = Policy::default();
    for first in terms.iter().filter(|t| !t.has_run) {
        let asking = Asking {
            variant: &first.variant,
            axis: &first.axis,
        };
        let wanted = (
            i64::from(first.per_answer.unwrap_or(usual.min_class_examples)),
            i64::from(first.groups.unwrap_or(usual.min_test_groups)),
        );
        rows.extend(shared(&asking, first.ranked, None, wanted));
    }
    rows
}

pub fn needs_without_a_case(sources: &[Source]) -> Vec<Requirement> {
    let mut axes: Vec<&str> = sources
        .iter()
        .filter(|source| source.role == "fit")
        .map(|source| source.axis.as_str())
        .collect();
    axes.sort_unstable();
    axes.dedup();
    let usual = Policy::default();
    let wanted = (
        i64::from(usual.min_class_examples),
        i64::from(usual.min_test_groups),
    );
    axes.into_iter()
        .flat_map(|axis| shared(&Asking { variant: "", axis }, true, None, wanted))
        .map(|need| Requirement {
            have: Some(0),
            ..need
        })
        .collect()
}

#[cfg(test)]
#[path = "learned_tests.rs"]
mod tests;
