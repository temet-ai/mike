use std::sync::LazyLock;

use regex::Regex;

use super::shell::{Segment, pattern};
use super::steps::Step;
use crate::dossier::build::checks::check_kind;

const MENTIONING: &[&str] = &[
    "rg", "grep", "egrep", "echo", "printf", "cat", "bat", "sed", "awk", "git", "gh", "ls", "eza",
    "fd", "find", "ps", "pgrep", "pkill", "kill", "tail", "head", "cut", "sort", "uniq", "wc",
    "jq", "diff", "less", "cd",
];
const PLUMBING: &[&str] = &[
    "sleep", "wait", "test", "[", "true", "false", "export", "source", "set", "unset", "local",
    "read", "for", "case", "done", "fi", "esac", "}", "break", "continue", "seq", "return", "trap",
    "tr", "stat", "date", "mkdir", "rm", "cp", "mv", "ln", "touch", "column", "tee", "xargs",
    "uptime", "setsid", "which", "strings", "file", "tar",
];
const INTERPRETERS: &[&str] = &[
    "python", "python3", "node", "ruby", "perl", "bash", "sh", "zsh", "ssh", "uv", "npx", "npm",
    "pnpm", "curl", "psql",
];

static NEXTEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*Summary \[[^\]]*\]\s+(?:\d+/)?\d+ tests? run: (.*)$"));
static CARGO_TEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*test result: (?:ok|FAILED)\. (.*)$"));
static PYTEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^=*\s*((?:\d+ [a-z]+(?:, )?)+) in \d[\d.]*s"));
static JS_TEST: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*Tests:?\s+(\d.*)$"));
static NODE_TEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^(?:#|ℹ) (pass|fail) (\d+)\s*$"));
static GO_TEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^(ok|FAIL)\s+\w[\w./-]*\s+\d[\d.]*s\b"));
static COUNT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(\d+) (passed|failed|errors?|timed out)\b"));
static COLOUR: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[[0-9;]*m"));
static FAILURE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?m)^error(?:\[E\d+\])?: |^FAILED |^\s*FAIL \[|\bpanicked at |^error: could not compile",
    )
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Family {
    CargoTest,
    Pytest,
    JsTest,
    GoTest,
    OtherTest,
    Lint,
    Typecheck,
    Build,
    Gate,
}

impl Family {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::CargoTest => "cargo_test",
            Self::Pytest => "pytest",
            Self::JsTest => "js_test",
            Self::GoTest => "go_test",
            Self::OtherTest => "other_test",
            Self::Lint => "lint",
            Self::Typecheck => "typecheck",
            Self::Build => "build",
            Self::Gate => "gate",
        }
    }

    fn is_test(self) -> bool {
        matches!(
            self,
            Self::CargoTest | Self::Pytest | Self::JsTest | Self::GoTest | Self::OtherTest
        )
    }

    fn of_line(line: &str) -> Option<Self> {
        Some(match check_kind(line)? {
            "test" => Self::of_test_line(line),
            "lint" => Self::Lint,
            "typecheck" => Self::Typecheck,
            "build" | "migrate" => Self::Build,
            _ => Self::Gate,
        })
    }

    fn of_test_line(line: &str) -> Self {
        let mentions = |words: &[&str]| words.iter().any(|word| line.contains(word));
        if mentions(&["cargo", "nextest", "scripts/cx"]) {
            Self::CargoTest
        } else if line.contains("pytest") {
            Self::Pytest
        } else if mentions(&["vitest", "npm "]) {
            Self::JsTest
        } else if line.contains("go test") {
            Self::GoTest
        } else {
            Self::OtherTest
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Tally {
    pub(super) passed: i64,
    pub(super) failed: i64,
}

impl Tally {
    pub(super) fn ran(self) -> i64 {
        self.passed + self.failed
    }

    fn add(&mut self, word: &str, count: i64) {
        if matches!(word, "passed" | "pass" | "ok") {
            self.passed += count;
        } else {
            self.failed += count;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CheckRun {
    pub(super) family: Family,
    pub(super) passed: bool,
    pub(super) tally: Tally,
    pub(super) line: String,
    pub(super) environment: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Reading {
    pub(super) runs: Vec<CheckRun>,
    pub(super) reread: Option<String>,
}

impl Reading {
    fn of(runs: Vec<CheckRun>) -> Self {
        Self { runs, reread: None }
    }
}

fn counted(summary: &Regex, output: &str) -> Tally {
    let mut tally = Tally::default();
    for line in summary
        .captures_iter(output)
        .filter_map(|found| found.get(1))
    {
        for found in COUNT.captures_iter(line.as_str()) {
            tally.add(&found[2], found[1].parse().unwrap_or(0));
        }
    }
    tally
}

fn node_tally(output: &str) -> Tally {
    let mut tally = Tally::default();
    for found in NODE_TEST.captures_iter(output) {
        tally.add(&found[1], found[2].parse().unwrap_or(0));
    }
    tally
}

fn go_tally(output: &str) -> Tally {
    let mut tally = Tally::default();
    for found in GO_TEST.captures_iter(output) {
        tally.add(&found[1], 1);
    }
    tally
}

pub(super) fn tallies(output: &str) -> Vec<(Family, Tally)> {
    let output = COLOUR.replace_all(output, "");
    let nextest = counted(&NEXTEST, &output);
    let cargo = if nextest.ran() > 0 {
        nextest
    } else {
        counted(&CARGO_TEST, &output)
    };
    let mut js = counted(&JS_TEST, &output);
    let node = node_tally(&output);
    js.passed += node.passed;
    js.failed += node.failed;
    [
        (Family::CargoTest, cargo),
        (Family::Pytest, counted(&PYTEST, &output)),
        (Family::JsTest, js),
        (Family::GoTest, go_tally(&output)),
    ]
    .into_iter()
    .filter(|(_, tally)| tally.ran() > 0)
    .collect()
}

pub(super) fn is_everyday(program: &str) -> bool {
    MENTIONING.contains(&program) || PLUMBING.contains(&program) || INTERPRETERS.contains(&program)
}

fn check_segment(segments: &[Segment]) -> Option<(Family, &Segment)> {
    segments
        .iter()
        .filter(|segment| {
            !MENTIONING.contains(&segment.name()) && segment.inner_command().is_none()
        })
        .find_map(|segment| Some((Family::of_line(&segment.line())?, segment)))
}

fn wrapping_program(segments: &[Segment]) -> Option<&Segment> {
    segments
        .iter()
        .find(|segment| !segment.program.is_empty() && !is_everyday(segment.name()))
}

#[derive(Debug)]
struct SavedOutput {
    name: String,
    line: String,
    seen: Vec<(Family, Tally)>,
}

#[derive(Debug, Default)]
pub(super) struct CheckLog {
    outputs: Vec<SavedOutput>,
}

fn file_name(path: &str, segments: &[Segment]) -> Option<String> {
    let resolved = match path.strip_prefix('$') {
        Some(variable) => segments
            .iter()
            .flat_map(|segment| &segment.assigned)
            .find(|(name, _)| name == variable.trim_matches(['{', '}']))
            .map(|(_, value)| value.as_str())?,
        None => path,
    };
    let name = resolved.rsplit('/').next().unwrap_or_default();
    (name.len() > 4 && name.contains('.')).then(|| name.to_owned())
}

fn environment(segments: &[Segment], check: &Segment) -> Vec<String> {
    let exported = segments
        .iter()
        .filter(|segment| segment.program == "export")
        .flat_map(|segment| &segment.arguments)
        .filter_map(|word| super::shell::assignment(word))
        .map(|(name, _)| name.to_owned());
    check
        .assigned
        .iter()
        .map(|(name, _)| name.clone())
        .chain(exported)
        .collect()
}

impl CheckLog {
    fn remember(&mut self, name: String, line: &str, seen: &[(Family, Tally)]) {
        self.outputs.retain(|saved| saved.name != name);
        self.outputs.push(SavedOutput {
            name,
            line: line.to_owned(),
            seen: seen.to_vec(),
        });
    }

    fn read_by(&mut self, step: &Step) -> Option<&mut SavedOutput> {
        self.outputs.iter_mut().rev().find(|saved| {
            step.command.contains(&saved.name) || step.file_path.contains(&saved.name)
        })
    }

    fn save_outputs(
        &mut self,
        step: &Step,
        segments: &[Segment],
        line: &str,
        seen: &[(Family, Tally)],
    ) {
        let written = segments
            .iter()
            .flat_map(|segment| &segment.written)
            .filter_map(|path| file_name(path, segments));
        for name in written {
            self.remember(name, line, seen);
        }
        if let Some(name) = step.background_id() {
            self.remember(name.to_owned(), line, &[]);
        }
    }

    fn reread(&mut self, step: &Step, tallies: &[(Family, Tally)]) -> Option<Reading> {
        let saved = self.read_by(step)?;
        let line = saved.line.clone();
        if tallies.is_empty() || saved.seen == tallies {
            return Some(Reading {
                runs: Vec::new(),
                reread: Some(line),
            });
        }
        saved.seen = tallies.to_vec();
        Some(Reading::of(by_tally(tallies, &line, &[])))
    }

    fn ran_check(
        &mut self,
        step: &Step,
        segments: &[Segment],
        check: (Family, &Segment),
        tallies: &[(Family, Tally)],
    ) -> Vec<CheckRun> {
        let (family, segment) = check;
        let line = segment.line();
        self.save_outputs(step, segments, &line, tallies);
        if step.left_running() {
            return Vec::new();
        }
        let environment = environment(segments, segment);
        if tallies.is_empty() {
            by_exit(step, family, segment, environment)
                .into_iter()
                .collect()
        } else {
            by_tally(tallies, &line, &environment)
        }
    }

    pub(super) fn read(&mut self, step: &Step, segments: &[Segment]) -> Reading {
        if !step.ran() {
            return Reading::default();
        }
        let tallies = tallies(step.output());
        if let Some(check) = check_segment(segments) {
            return Reading::of(self.ran_check(step, segments, check, &tallies));
        }
        if let Some(reading) = self.reread(step, &tallies) {
            return reading;
        }
        let Some(wrapper) = wrapping_program(segments) else {
            return Reading::default();
        };
        let line = wrapper.line();
        if !tallies.is_empty() || step.left_running() {
            self.save_outputs(step, segments, &line, &tallies);
        }
        Reading::of(by_tally(&tallies, &line, &environment(segments, wrapper)))
    }
}

fn by_tally(tallies: &[(Family, Tally)], line: &str, environment: &[String]) -> Vec<CheckRun> {
    tallies
        .iter()
        .map(|(family, tally)| CheckRun {
            family: *family,
            passed: tally.failed == 0,
            tally: *tally,
            line: line.to_owned(),
            environment: environment.to_vec(),
        })
        .collect()
}

fn by_exit(
    step: &Step,
    family: Family,
    check: &Segment,
    environment: Vec<String>,
) -> Option<CheckRun> {
    let failed =
        FAILURE_LINE.is_match(step.output()) || (step.reported_failure() && check.exit_carries);
    let passed = !failed && !step.reported_failure() && check.exit_carries && !family.is_test();
    (failed || passed).then(|| CheckRun {
        family,
        passed,
        tally: Tally::default(),
        line: check.line(),
        environment,
    })
}
