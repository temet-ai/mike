use std::sync::LazyLock;

use regex::Regex;

use super::effect::{git_subcommand, program_name};
use super::pattern;
use super::steps::{Join, Step};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Runner {
    CargoTest,
    Nextest,
    CargoBuild,
    Pytest,
    Vitest,
    GoTest,
    SvelteCheck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    TheEnd,
    SomeLines,
}

static RUNNERS: LazyLock<[(Runner, Regex); 7]> = LazyLock::new(|| {
    [
        (
            Runner::Nextest,
            pattern(r"\b(cargo|scripts/cx)\s+nextest\s+run\b"),
        ),
        (Runner::CargoTest, pattern(r"\b(cargo|scripts/cx)\s+test\b")),
        (
            Runner::CargoBuild,
            pattern(r"\b(cargo|scripts/cx)\s+(build|check|clippy)\b"),
        ),
        (Runner::Pytest, pattern(r"\bpytest\b")),
        (
            Runner::Vitest,
            pattern(r"\bvitest\b|\b(pnpm|npm)\s+(run\s+)?test\b"),
        ),
        (Runner::GoTest, pattern(r"\bgo\s+test\b")),
        (
            Runner::SvelteCheck,
            pattern(r"\bsvelte-check\b|\bpnpm\s+check\b"),
        ),
    ]
});

const RUNS_NOTHING: [&str; 4] = ["--no-run", "--help", "--list", "list"];

static COLOURS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\x1b\[[0-9;]*m"));
static ERROR: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^error(\[E\d+\])?:"));
static NEXTEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*Summary \[[^\]\n]*\]\s+(\d+)(/\d+)? tests? run: (.*)$"));
static PASSED: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(\d+) passed"));
static WENT_WRONG: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(failed|timed out|errors?)\b"));
static TEST_RESULT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*test result: (ok|FAILED)\."));
static FINISHED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^\s*Finished .*(profile|target\(s\))"));
static PYTEST: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?m)^=*\s*(\d+ (?:passed|failed|errors?|skipped|warnings?|deselected|xfailed|xpassed)\b.*) in [\d.]+s",
    )
});
static VITEST_FILES: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*Test Files\s+(.+)$"));
static VITEST_TESTS: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*Tests\s+(.+)$"));
static VITEST_ERRORS: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^\s*Errors\s+\d+"));
static GO_OK: LazyLock<Regex> = LazyLock::new(|| pattern(r"^ok\s+\S+\s"));
static GO_FAIL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?m)^(FAIL|--- FAIL)\b"));
static SVELTE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?m)(?:svelte-check found|COMPLETED \d+ FILES) (\d+) (?:errors?|ERRORS)\b")
});

fn runner(step: &Step) -> Option<Runner> {
    let is_idle = |word: &String| RUNS_NOTHING.contains(&word.as_str());
    if step.words.iter().any(is_idle) {
        return None;
    }
    let text = step.words.join(" ");
    RUNNERS
        .iter()
        .find(|(_, called)| called.is_match(&text))
        .map(|(runner, _)| *runner)
}

fn may_print_the_line_of(other: Runner, wanted: Runner) -> bool {
    let is_cargo = |one: Runner| {
        matches!(
            one,
            Runner::CargoBuild | Runner::CargoTest | Runner::Nextest
        )
    };
    other == wanted || (wanted == Runner::CargoBuild && is_cargo(other))
}

const SAYS_ONLY_ITS_OWN: [&str; 46] = [
    ":", "[", "[[", "basename", "break", "cd", "chmod", "continue", "cp", "date", "declare", "df",
    "dirname", "do", "done", "du", "echo", "esac", "exit", "export", "fi", "for", "kill", "local",
    "ls", "mkdir", "mktemp", "mv", "pgrep", "printf", "ps", "pwd", "readlink", "realpath", "rm",
    "seq", "set", "setopt", "sleep", "stat", "test", "touch", "true", "unsetopt", "wait", "wc",
];

const QUIET_GIT: [&str; 14] = [
    "add",
    "branch",
    "checkout",
    "commit",
    "config",
    "fetch",
    "push",
    "remote",
    "restore",
    "rev-parse",
    "stash",
    "status",
    "switch",
    "worktree",
];

fn may_print_the_line(step: &Step, wanted: Runner) -> bool {
    let shows_another = |inner: &Step| may_print_the_line(inner, wanted);
    if step.within.iter().any(shows_another) {
        return true;
    }
    let only_keeps_a_variable = step.words.is_empty();
    if only_keeps_a_variable {
        return false;
    }
    if let Some(other) = runner(step) {
        return may_print_the_line_of(other, wanted);
    }
    match program_name(&step.words) {
        "git" => !git_subcommand(&step.words).is_some_and(|sub| QUIET_GIT.contains(&sub)),
        name => !SAYS_ONLY_ITS_OWN.contains(&name),
    }
}

pub fn shows_the_end(step: &Step) -> bool {
    shown_by(program_name(&step.words)) == Some(Shown::TheEnd)
}

fn shown_by(program: &str) -> Option<Shown> {
    match program {
        "tail" | "cat" | "tee" => Some(Shown::TheEnd),
        "grep" | "egrep" | "rg" | "head" | "sort" | "uniq" => Some(Shown::SomeLines),
        _ => None,
    }
}

fn less_of(one: Shown, other: Shown) -> Shown {
    if one == Shown::SomeLines { one } else { other }
}

fn file_written(step: &Step) -> Option<&str> {
    let mut words = step.words.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let target = ["&>", "1>", ">"]
            .iter()
            .find_map(|sign| word.strip_prefix(sign));
        match target {
            Some("") => return words.next(),
            Some(file) if !file.starts_with(['>', '&']) => return Some(file),
            _ => {}
        }
    }
    None
}

fn hides_its_errors(step: &Step) -> bool {
    step.words
        .iter()
        .any(|word| word.starts_with("2>") && word != "2>&1")
}

struct Trail {
    shown: Option<Shown>,
    own: Vec<usize>,
}

fn trail(steps: &[Step], at: usize) -> Trail {
    let mut own = vec![at];
    let mut shown = Some(Shown::TheEnd);
    let mut here = at;
    while steps[here].join == Some(Join::Pipe) && here + 1 < steps.len() {
        here += 1;
        own.push(here);
        shown = shown
            .zip(shown_by(program_name(&steps[here].words)))
            .map(|(so_far, now)| less_of(so_far, now));
    }
    let Some(file) = file_written(&steps[here]) else {
        return Trail { shown, own };
    };
    let reads_it = |step: &Step| step.words.iter().skip(1).any(|word| word == file);
    let readers: Vec<usize> = (here + 1..steps.len())
        .filter(|later| file != "_" && reads_it(&steps[*later]))
        .collect();
    let read = readers
        .iter()
        .map(|later| shown_by(program_name(&steps[*later].words)))
        .collect::<Option<Vec<Shown>>>()
        .and_then(|all| all.into_iter().reduce(less_of));
    own.extend(readers);
    Trail {
        shown: shown.zip(read).map(|(so_far, now)| less_of(so_far, now)),
        own,
    }
}

fn nextest(output: &str) -> Option<bool> {
    let runs: Vec<_> = NEXTEST.captures_iter(output).collect();
    if runs.is_empty() {
        return None;
    }
    let verdicts: Vec<Option<bool>> = runs
        .iter()
        .map(|run| {
            if run.get(2).is_some() || WENT_WRONG.is_match(&run[3]) {
                return Some(false);
            }
            let passed = PASSED.captures(&run[3])?;
            (passed[1] == run[1] && &run[1] != "0").then_some(true)
        })
        .collect();
    if verdicts.contains(&Some(false)) {
        return Some(false);
    }
    verdicts.iter().all(Option::is_some).then_some(true)
}

fn cargo_test(output: &str, shown: Shown, step: &Step) -> Option<bool> {
    let results: Vec<_> = TEST_RESULT
        .captures_iter(output)
        .map(|found| &found[1] == "ok")
        .collect();
    if results.contains(&false) {
        return Some(false);
    }
    let shows_a_failure = shown == Shown::TheEnd && !hides_its_errors(step);
    (shows_a_failure && !results.is_empty() && !ERROR.is_match(output)).then_some(true)
}

fn pytest(output: &str) -> Option<bool> {
    let last = PYTEST.captures_iter(output).last()?;
    if WENT_WRONG.is_match(&last[1]) {
        return Some(false);
    }
    last[1].contains(" passed").then_some(true)
}

fn vitest(output: &str, shown: Shown) -> Option<bool> {
    let files = VITEST_FILES.captures(output)?;
    let tests = VITEST_TESTS.captures(output)?;
    let is_wrong = [&files[1], &tests[1]]
        .iter()
        .any(|line| WENT_WRONG.is_match(line));
    if is_wrong || VITEST_ERRORS.is_match(output) {
        return Some(false);
    }
    let all_passed = files[1].contains(" passed") && tests[1].contains(" passed");
    (shown == Shown::TheEnd && all_passed).then_some(true)
}

fn go_test(output: &str, shown: Shown) -> Option<bool> {
    if GO_FAIL.is_match(output) {
        return Some(false);
    }
    let last = output.lines().rfind(|line| !line.trim().is_empty())?;
    (shown == Shown::TheEnd && GO_OK.is_match(last)).then_some(true)
}

fn said(runner: Runner, output: &str, (shown, step): (Shown, &Step)) -> Option<bool> {
    match runner {
        Runner::Nextest => nextest(output),
        Runner::CargoTest => cargo_test(output, shown, step),
        Runner::CargoBuild if ERROR.is_match(output) => Some(false),
        Runner::CargoBuild => FINISHED.is_match(output).then_some(true),
        Runner::Pytest => pytest(output),
        Runner::Vitest => vitest(output, shown),
        Runner::GoTest => go_test(output, shown),
        Runner::SvelteCheck => {
            let warnings_fail = step.words.iter().any(|word| word == "--fail-on-warnings");
            let last = SVELTE.captures_iter(output).last()?;
            match &last[1] {
                "0" => (!warnings_fail).then_some(true),
                _ => Some(false),
            }
        }
    }
}

pub fn says_it_passed(steps: &[Step], at: usize, output: &str) -> Option<bool> {
    let wanted = runner(&steps[at])?;
    let trail = trail(steps, at);
    let shown = trail.shown?;
    let only_filters = |other: usize| {
        other > 0
            && steps[other - 1].join == Some(Join::Pipe)
            && shown_by(program_name(&steps[other].words)).is_some()
    };
    let is_unclear = steps
        .iter()
        .enumerate()
        .filter(|(other, _)| !trail.own.contains(other) && !only_filters(*other))
        .any(|(_, step)| may_print_the_line(step, wanted));
    if is_unclear {
        return None;
    }
    let output = COLOURS.replace_all(output, "");
    said(wanted, &output, (shown, &steps[at]))
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod tests;
