use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::checks::is_everyday;
use super::recoveries::is_temporary;
use super::shell::{Segment, pattern, segments};
use super::steps::Step;

const REACH: usize = 12;

static ADDRESS: LazyLock<Regex> = LazyLock::new(|| pattern(r#"https?://[^\s"'?#)]+"#));
static NAMED_PATH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^~?/?(?:[\w.@-]+/){2,}[\w.@-]+$"));
static UNIT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\w@-]+(?:\.[\w-]+)*\.(?:service|timer|socket|sock)$"));
static PROGRAM: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z_][\w.+-]*$"));

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Detour {
    pub(super) attempt: usize,
    pub(super) between: Vec<usize>,
    pub(super) success: usize,
}

fn target(word: &str) -> Option<String> {
    if let Some(address) = ADDRESS.find(word) {
        return Some(address.as_str().trim_end_matches('/').to_owned());
    }
    let named = NAMED_PATH.is_match(word)
        && !word.starts_with("/dev/")
        && !word.contains("/bin/")
        && !is_temporary(word);
    (named || UNIT.is_match(word)).then(|| word.to_owned())
}

fn targets(segments: &[Segment]) -> BTreeSet<String> {
    segments
        .iter()
        .filter(|segment| segment.program != "cd")
        .flat_map(|segment| &segment.arguments)
        .filter_map(|word| target(word))
        .collect()
}

fn programs(segments: &[Segment]) -> BTreeSet<String> {
    segments
        .iter()
        .map(Segment::name)
        .filter(|name| PROGRAM.is_match(name) && !is_everyday(name))
        .map(str::to_owned)
        .collect()
}

fn answered(step: &Step) -> bool {
    step.ran()
        && !step.reported_failure()
        && !step.stalled()
        && !step.left_running()
        && !step.output().trim().is_empty()
}

fn detour_from(steps: &[&Step], attempt: usize) -> Option<Detour> {
    let stalled = steps[attempt];
    let first = segments(&stalled.command);
    let wanted = targets(&first);
    if wanted.is_empty() {
        return None;
    }
    let mut tried = programs(&first);
    let mut between = Vec::new();
    for (at, step) in steps.iter().enumerate().skip(attempt + 1).take(REACH) {
        if step.turn_id != stalled.turn_id {
            return None;
        }
        let parsed = segments(&step.command);
        let used = programs(&parsed);
        if !targets(&parsed).is_disjoint(&wanted) {
            if answered(step) && !used.is_subset(&tried) {
                return Some(Detour {
                    attempt,
                    between,
                    success: at,
                });
            }
            between.push(at);
        }
        tried.extend(used);
    }
    None
}

pub(super) fn detours(steps: &[&Step]) -> Vec<Detour> {
    let mut found = Vec::new();
    let mut from = 0;
    while from < steps.len() {
        let detour = steps[from]
            .stalled()
            .then(|| detour_from(steps, from))
            .flatten();
        from = match detour {
            Some(detour) => {
                let next = detour.success + 1;
                found.push(detour);
                next
            }
            None => from + 1,
        };
    }
    found
}
