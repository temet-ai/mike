use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::store::persistence::improvement::interval::{READ_POINT_N, newcombe_interval};

#[derive(Debug, Clone, Default, sqlx::FromRow)]
pub(super) struct Opportunity {
    pub(super) family_id: i64,
    pub(super) lesson_id: i64,
    pub(super) decision: String,
    pub(super) revision: Option<String>,
    pub(super) project: Option<String>,
    pub(super) model: Option<String>,
    pub(super) turn_id: Option<i64>,
    pub(super) opened_by_operator: bool,
    pub(super) given_in_time: bool,
    pub(super) already_there: bool,
    pub(super) use_verdict: Option<String>,
    pub(super) use_verdict_is_ours: bool,
    pub(super) reaction: Option<String>,
    pub(super) reaction_is_ours: bool,
    pub(super) reaction_is_stale: bool,
    pub(super) check_after_last_change: Option<i64>,
    pub(super) checks_failed: Option<i64>,
    pub(super) tool_errors: Option<i64>,
    pub(super) tool_calls: Option<i64>,
    pub(super) output_tokens: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Arm {
    Supplied,
    LetThrough,
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    In(Arm),
    GivenAndHeldBack,
    AlreadyThere,
    NotDelivered,
    ReachedAnyway,
    NoTurn,
}

impl Opportunity {
    fn place(&self) -> Place {
        if self.turn_id.is_none() {
            return Place::NoTurn;
        }
        if self.already_there {
            return Place::AlreadyThere;
        }
        match (self.decision.as_str(), self.given_in_time) {
            ("keep", true) => Place::In(Arm::Supplied),
            ("let_through", true) => Place::In(Arm::LetThrough),
            ("hold", false) => Place::In(Arm::Quiet),
            ("hold", true) => Place::ReachedAnyway,
            _ => Place::NotDelivered,
        }
    }

    fn usable_verdict(&self) -> Option<&str> {
        self.use_verdict
            .as_deref()
            .filter(|_| !self.use_verdict_is_ours)
    }

    fn usable_reaction(&self) -> Option<&str> {
        self.reaction
            .as_deref()
            .filter(|_| !self.reaction_is_ours && !self.reaction_is_stale)
    }

    fn subject(&self) -> Subject {
        let or = |value: &Option<String>, missing: &str| {
            value.clone().unwrap_or_else(|| missing.to_owned())
        };
        Subject {
            project: or(&self.project, "(unresolved)"),
            model: or(&self.model, "(not recorded)"),
            lesson_id: self.lesson_id,
            revision: or(&self.revision, "(not recorded)"),
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub(super) struct Tasks {
    opportunities: i64,
    tasks: i64,
    compared: i64,
    only_one_side: i64,
    given_and_held_back: i64,
    already_there: i64,
    not_delivered: i64,
    reached_anyway: i64,
    no_turn: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Subject {
    project: String,
    model: String,
    lesson_id: i64,
    revision: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
struct Usage {
    followed: i64,
    followed_then_corrected: i64,
    not_followed: i64,
    not_followed_then_corrected: i64,
    did_not_apply: i64,
    unknown: i64,
    own_verdicts_left_out: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
struct Reactions {
    corrected: i64,
    redirected: i64,
    accepted: i64,
    unknown: i64,
    own_verdicts_left_out: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
struct Proof {
    passed: i64,
    failed: i64,
    unknown: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
struct Medians {
    failed_checks: Option<f64>,
    tool_errors: Option<f64>,
    tool_calls: Option<f64>,
    output_tokens: Option<f64>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
struct Figures {
    tasks: i64,
    opened_by_operator: i64,
    usage: Option<Usage>,
    reaction: Reactions,
    check_after_last_change: Proof,
    whole_turn_medians: Medians,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Reading {
    TooFew {
        given_known: i64,
        quiet_known: i64,
        needed_on_each_side: i64,
    },
    Measured {
        given_minus_quiet: f64,
        low: f64,
        high: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Difference {
    outcome: &'static str,
    given: Arm,
    #[serde(flatten)]
    reading: Reading,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct Group {
    #[serde(flatten)]
    subject: Subject,
    supplied: Figures,
    let_through: Figures,
    quiet: Figures,
    differences: Vec<Difference>,
}

type Arms<'a> = BTreeMap<Arm, Vec<&'a Opportunity>>;

fn by_task(opportunities: &[Opportunity]) -> BTreeMap<(i64, i64), Vec<&Opportunity>> {
    let mut tasks: BTreeMap<(i64, i64), Vec<&Opportunity>> = BTreeMap::new();
    for opportunity in opportunities {
        tasks
            .entry((opportunity.family_id, opportunity.lesson_id))
            .or_default()
            .push(opportunity);
    }
    tasks
}

fn place_of(asked: &[&Opportunity], first: &Opportunity) -> Place {
    let arms: BTreeSet<Arm> = asked
        .iter()
        .filter_map(|opportunity| match opportunity.place() {
            Place::In(arm) => Some(arm),
            _ => None,
        })
        .collect();
    if arms.len() > 1 {
        Place::GivenAndHeldBack
    } else {
        first.place()
    }
}

fn count(items: usize) -> i64 {
    i64::try_from(items).unwrap_or(i64::MAX)
}

pub(super) fn compare(opportunities: &[Opportunity]) -> (Tasks, Vec<Group>) {
    let mut tasks = Tasks {
        opportunities: count(opportunities.len()),
        ..Tasks::default()
    };
    let mut subjects: BTreeMap<Subject, Arms<'_>> = BTreeMap::new();
    for asked in by_task(opportunities).into_values() {
        let Some(first) = asked.first().copied() else {
            continue;
        };
        tasks.tasks += 1;
        match place_of(&asked, first) {
            Place::In(arm) => subjects
                .entry(first.subject())
                .or_default()
                .entry(arm)
                .or_default()
                .push(first),
            Place::GivenAndHeldBack => tasks.given_and_held_back += 1,
            Place::AlreadyThere => tasks.already_there += 1,
            Place::NotDelivered => tasks.not_delivered += 1,
            Place::ReachedAnyway => tasks.reached_anyway += 1,
            Place::NoTurn => tasks.no_turn += 1,
        }
    }
    let mut groups = Vec::new();
    for (subject, arms) in subjects {
        let size = count(arms.values().map(Vec::len).sum());
        if arms.contains_key(&Arm::Quiet) && arms.len() > 1 {
            tasks.compared += size;
            groups.push(group(subject, &arms));
        } else {
            tasks.only_one_side += size;
        }
    }
    (tasks, groups)
}

fn group(subject: Subject, arms: &Arms<'_>) -> Group {
    let of = |arm: Arm| arms.get(&arm).map_or(&[][..], Vec::as_slice);
    let supplied = figures(Arm::Supplied, of(Arm::Supplied));
    let let_through = figures(Arm::LetThrough, of(Arm::LetThrough));
    let quiet = figures(Arm::Quiet, of(Arm::Quiet));
    let differences = if supplied.tasks > 0 {
        Vec::from(chosen_against_quiet(&supplied, &quiet))
    } else {
        Vec::new()
    };
    Group {
        subject,
        supplied,
        let_through,
        quiet,
        differences,
    }
}

fn figures(arm: Arm, tasks: &[&Opportunity]) -> Figures {
    let median_of = |value: fn(&Opportunity) -> Option<i64>| {
        median(tasks.iter().filter_map(|task| value(task)).collect())
    };
    Figures {
        tasks: count(tasks.len()),
        opened_by_operator: count(tasks.iter().filter(|task| task.opened_by_operator).count()),
        usage: (arm != Arm::Quiet).then(|| usage(tasks)),
        reaction: reactions(tasks),
        check_after_last_change: proof(tasks),
        whole_turn_medians: Medians {
            failed_checks: median_of(|task| task.checks_failed),
            tool_errors: median_of(|task| task.tool_errors),
            tool_calls: median_of(|task| task.tool_calls),
            output_tokens: median_of(|task| task.output_tokens),
        },
    }
}

fn usage(tasks: &[&Opportunity]) -> Usage {
    let mut usage = Usage::default();
    for task in tasks {
        let verdict = task.usable_verdict();
        match verdict {
            Some("used" | "came_back") => usage.followed += 1,
            Some("ignored" | "corrected_anyway") => usage.not_followed += 1,
            Some("not_applicable") => usage.did_not_apply += 1,
            _ => usage.unknown += 1,
        }
        usage.followed_then_corrected += i64::from(verdict == Some("came_back"));
        usage.not_followed_then_corrected += i64::from(verdict == Some("corrected_anyway"));
        usage.own_verdicts_left_out += i64::from(task.use_verdict_is_ours);
    }
    usage
}

fn reactions(tasks: &[&Opportunity]) -> Reactions {
    let mut reactions = Reactions::default();
    for task in tasks {
        match task.usable_reaction() {
            Some("corrected") => reactions.corrected += 1,
            Some("redirected") => reactions.redirected += 1,
            Some("accepted") => reactions.accepted += 1,
            _ => reactions.unknown += 1,
        }
        reactions.own_verdicts_left_out += i64::from(task.reaction_is_ours);
    }
    reactions
}

fn proof(tasks: &[&Opportunity]) -> Proof {
    let mut proof = Proof::default();
    for task in tasks {
        match task.check_after_last_change {
            Some(0) => proof.passed += 1,
            Some(_) => proof.failed += 1,
            None => proof.unknown += 1,
        }
    }
    proof
}

fn median(mut values: Vec<i64>) -> Option<f64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    let upper = *values.get(middle)? as f64;
    if values.len() % 2 == 1 {
        return Some(upper);
    }
    let lower = *values.get(middle.checked_sub(1)?)? as f64;
    Some(f64::midpoint(lower, upper))
}

fn chosen_against_quiet(supplied: &Figures, quiet: &Figures) -> [Difference; 2] {
    let corrected = |figures: &Figures| {
        let seen = &figures.reaction;
        (
            seen.corrected,
            seen.corrected + seen.redirected + seen.accepted,
        )
    };
    let failed = |figures: &Figures| {
        let seen = &figures.check_after_last_change;
        (seen.failed, seen.failed + seen.passed)
    };
    [
        Difference {
            outcome: "corrected",
            given: Arm::Supplied,
            reading: reading(corrected(supplied), corrected(quiet)),
        },
        Difference {
            outcome: "check_failed_after_last_change",
            given: Arm::Supplied,
            reading: reading(failed(supplied), failed(quiet)),
        },
    ]
}

fn reading((given, given_known): (i64, i64), (quiet, quiet_known): (i64, i64)) -> Reading {
    let enough = given_known >= READ_POINT_N && quiet_known >= READ_POINT_N;
    let interval = enough
        .then(|| newcombe_interval(quiet, quiet_known, given, given_known))
        .flatten();
    match interval {
        Some(interval) => Reading::Measured {
            given_minus_quiet: interval.diff,
            low: interval.low,
            high: interval.high,
        },
        None => Reading::TooFew {
            given_known,
            quiet_known,
            needed_on_each_side: READ_POINT_N,
        },
    }
}

#[cfg(test)]
#[path = "comparisons_tests.rs"]
mod tests;
