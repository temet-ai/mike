use std::sync::LazyLock;

use regex::Regex;

use super::checks::{CheckLog, CheckRun, Family};
use super::shell::{Segment, pattern, segments};
use super::steps::Step;

const DIAGNOSTIC_VARIABLES: [&str; 3] = ["RUST_BACKTRACE", "RUST_LOG", "CARGO_TERM_COLOR"];
const PACKAGE_TOOLS: [&str; 6] = ["npm", "pnpm", "yarn", "cargo", "pip", "uv"];
const PACKAGE_ACTIONS: [&str; 5] = ["install", "add", "remove", "update", "sync"];

static TEMPORARY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"scratchpad|/tmp/|^\$|\.(?:log|txt|out)$"));
static SCRIPTED_WRITE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\.write\(|\bwrite_text\(|\bwriteFileSync\("));
static HEREDOC_TO_FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?m)>\s*(\S+)\s*<<|<<-?\s*['"]?\w+['"]?\s*>\s*(\S+)"#));

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Recovery {
    pub(super) family: Family,
    pub(super) failures: Vec<usize>,
    pub(super) hidden_failures: usize,
    pub(super) readings: Vec<usize>,
    pub(super) changes: Vec<usize>,
    pub(super) success: usize,
    pub(super) passed: Option<i64>,
    pub(super) lines: Vec<String>,
}

impl Recovery {
    pub(super) fn first(&self) -> usize {
        self.failures.first().copied().unwrap_or(self.success)
    }

    pub(super) fn length(&self) -> usize {
        self.success - self.first()
    }
}

#[derive(Debug)]
struct Open {
    family: Family,
    place: Option<String>,
    failures: Vec<(usize, CheckRun, bool)>,
    readings: Vec<usize>,
    changes: Vec<usize>,
}

pub(super) fn is_temporary(path: &str) -> bool {
    TEMPORARY.is_match(path)
}

fn edits_in_place(segment: &Segment) -> bool {
    let flagged = |prefix: &str| {
        segment
            .arguments
            .iter()
            .any(|word| word.starts_with(prefix))
    };
    match segment.name() {
        "sed" | "gsed" => flagged("-i") || flagged("--in-place"),
        "perl" => segment
            .arguments
            .iter()
            .any(|word| word.starts_with('-') && !word.starts_with("--") && word.contains('i')),
        "patch" => true,
        "git" => segment
            .arguments
            .first()
            .is_some_and(|word| word == "apply"),
        _ => false,
    }
}

fn changes_packages(segment: &Segment) -> bool {
    PACKAGE_TOOLS.contains(&segment.name())
        && segment
            .arguments
            .first()
            .is_some_and(|word| PACKAGE_ACTIONS.contains(&word.as_str()))
}

fn writes_a_file(command: &str) -> bool {
    SCRIPTED_WRITE.is_match(command)
        || HEREDOC_TO_FILE
            .captures_iter(command)
            .filter_map(|found| found.get(1).or_else(|| found.get(2)))
            .any(|path| !is_temporary(path.as_str()) && !path.as_str().starts_with('&'))
}

fn changed_something(step: &Step, segments: &[Segment]) -> bool {
    if !step.ran() || step.reported_failure() {
        return false;
    }
    if step.is_edit_tool() {
        return !is_temporary(&step.file_path);
    }
    step.tool_name == "Bash"
        && (writes_a_file(&step.command)
            || segments
                .iter()
                .any(|segment| edits_in_place(segment) || changes_packages(segment)))
}

fn place(segments: &[Segment]) -> Option<String> {
    segments
        .iter()
        .find(|segment| segment.program == "cd")
        .and_then(|segment| segment.arguments.first())
        .filter(|path| path.starts_with(['/', '~']))
        .map(|path| path.trim_end_matches('/').to_owned())
}

fn holds(outer: &str, inner: &str) -> bool {
    inner
        .strip_prefix(outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn same_place(left: Option<&str>, right: Option<&str>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => holds(left, right) || holds(right, left),
        _ => true,
    }
}

impl Open {
    fn covered_by(&self, run: &CheckRun) -> bool {
        let widest = self
            .failures
            .iter()
            .map(|(_, failure, _)| failure.tally.ran())
            .max()
            .unwrap_or(0);
        if widest > 0 {
            run.tally.passed >= widest
        } else {
            self.failures
                .iter()
                .any(|(_, failure, _)| failure.line == run.line)
        }
    }

    fn new_environment(&self, run: &CheckRun) -> bool {
        run.environment.iter().any(|name| {
            !DIAGNOSTIC_VARIABLES.contains(&name.as_str())
                && self
                    .failures
                    .iter()
                    .all(|(_, failure, _)| !failure.environment.contains(name))
        })
    }

    fn recovered(self, success: usize, run: &CheckRun) -> Option<Recovery> {
        let new_environment = self.new_environment(run);
        let mut changes = self.changes;
        if changes.is_empty() && !new_environment {
            return None;
        }
        if new_environment {
            changes.push(success);
        }
        let mut lines: Vec<String> = self
            .failures
            .iter()
            .map(|(_, failure, _)| failure.line.clone())
            .chain(std::iter::once(run.line.clone()))
            .collect();
        lines.sort();
        lines.dedup();
        changes.dedup();
        Some(Recovery {
            family: self.family,
            hidden_failures: self
                .failures
                .iter()
                .filter(|(_, _, hidden)| *hidden)
                .count(),
            failures: self.failures.iter().map(|(at, _, _)| *at).collect(),
            readings: self.readings,
            changes,
            success,
            passed: (run.tally.passed > 0).then_some(run.tally.passed),
            lines,
        })
    }
}

#[derive(Default)]
struct Tracker {
    open: Vec<Open>,
    log: CheckLog,
    found: Vec<Recovery>,
}

impl Tracker {
    fn failed(&mut self, at: usize, run: CheckRun, place: Option<String>, hidden: bool) {
        let known = self.open.iter_mut().find(|open| {
            open.family == run.family && same_place(open.place.as_deref(), place.as_deref())
        });
        if let Some(open) = known {
            open.failures.push((at, run, hidden));
            return;
        }
        self.open.push(Open {
            family: run.family,
            place,
            failures: vec![(at, run, hidden)],
            readings: Vec::new(),
            changes: Vec::new(),
        });
    }

    fn passed(&mut self, at: usize, run: &CheckRun, place: Option<&str>) {
        let (covered, open): (Vec<Open>, Vec<Open>) = std::mem::take(&mut self.open)
            .into_iter()
            .partition(|open| {
                open.family == run.family
                    && same_place(open.place.as_deref(), place)
                    && open.covered_by(run)
            });
        self.open = open;
        self.found.extend(
            covered
                .into_iter()
                .filter_map(|open| open.recovered(at, run)),
        );
    }

    fn reread(&mut self, at: usize, line: &str) {
        let failed_on = |open: &&mut Open| {
            open.failures
                .iter()
                .any(|(_, failure, _)| failure.line == line)
        };
        for open in self.open.iter_mut().filter(failed_on) {
            open.readings.push(at);
        }
    }

    fn step(&mut self, at: usize, step: &Step) {
        let segments = segments(&step.command);
        if changed_something(step, &segments) {
            for open in &mut self.open {
                open.changes.push(at);
            }
        }
        let place = place(&segments);
        let reading = self.log.read(step, &segments);
        if let Some(line) = reading.reread {
            self.reread(at, &line);
        }
        for run in reading.runs {
            if run.passed {
                self.passed(at, &run, place.as_deref());
            } else {
                self.failed(at, run, place.clone(), !step.reported_failure());
            }
        }
    }
}

pub(super) fn recoveries(steps: &[&Step]) -> Vec<Recovery> {
    let mut tracker = Tracker::default();
    for (at, step) in steps.iter().enumerate() {
        tracker.step(at, step);
    }
    tracker.found
}
