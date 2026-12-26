use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{head, tail};

const LINES_BEFORE: usize = 2;
const LINES_AFTER: usize = 12;
const SIGNED_NAMES: usize = 20;
const HIDDEN: &str = "[hidden]";

static ESCAPES: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").ok());
static SECRETS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)(\b[a-z_]*(?:password|passwd|secret|token|api_?key|authorization)\b["']?\s*[=:]\s*(?:bearer\s+)?["']?)[^\s"',;]{4,}"#,
        r"|(\b(?:sk|ghp|gho|ghs|github_pat|xox[abp])[-_])[A-Za-z0-9_-]{8,}",
        r"|(://[^/\s:@]+:)[^@\s/]+",
    ))
    .ok()
});
static ERROR: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?m)^\s*(?:error(?:\[[A-Z]?\d+\])?: .*|E\s{3,}\S.*|.*\bpanicked at .*",
        r"|(?:FAIL|FAILED|not ok|✗|×)[ :\[].*|.*\b[A-Za-z]*(?:Error|Exception): .*|.*error TS\d+: .*",
        r"|.*: (?:No such file or directory|Permission denied|command not found)\b.*)$",
    ))
    .ok()
});
static FAILING_TEST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?m)(?:^\s*FAIL(?:ED)?\s+(?:\[[^\]]*\]\s*)?(?:\([^)]*\)\s*)?(\S+(?: \S+::\S+)?)",
        r"|^test (\S+) \.\.\. FAILED|^not ok \d+ -? ?(.+)$)",
    ))
    .ok()
});
static NOISE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\d{4}-\d\d-\d\dT?[\d:.Z+ ]*|/(?:tmp|var/folders|private)/\S+|0x[0-9a-fA-F]+",
        r"|\b[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}\b|\b[0-9a-f]{12,}\b|\d+(?:\.\d+)?",
    ))
    .ok()
});

fn replaced(pattern: &LazyLock<Option<Regex>>, text: &str, with: &str) -> String {
    pattern.as_ref().map_or_else(
        || text.to_owned(),
        |re| re.replace_all(text, with).into_owned(),
    )
}

pub fn cleaned(output: &str) -> String {
    let plain = replaced(&ESCAPES, output, "");
    replaced(&SECRETS, &plain, &format!("$1$2$3{HIDDEN}"))
}

pub fn first_error(cleaned: &str) -> Option<&str> {
    let found = ERROR.as_ref()?.find(cleaned)?;
    Some(found.as_str().trim())
}

pub fn failing_tests(cleaned: &str) -> BTreeSet<String> {
    let Some(re) = FAILING_TEST.as_ref() else {
        return BTreeSet::new();
    };
    re.captures_iter(cleaned)
        .filter_map(|found| (1..=3).find_map(|at| found.get(at)))
        .map(|name| name.as_str().trim().to_owned())
        .collect()
}

pub fn signature(cleaned: &str) -> String {
    let tests = failing_tests(cleaned);
    if !tests.is_empty() {
        let named: Vec<String> = tests.into_iter().take(SIGNED_NAMES).collect();
        return format!("tests {}", named.join(" "));
    }
    let line = first_error(cleaned)
        .or_else(|| {
            cleaned
                .lines()
                .map(str::trim)
                .rfind(|line| !line.is_empty())
        })
        .unwrap_or_default();
    replaced(&NOISE, line, "#")
}

fn around_first_error(cleaned: &str) -> Option<String> {
    let line = first_error(cleaned)?;
    let lines: Vec<&str> = cleaned.lines().collect();
    let at = lines.iter().position(|l| l.trim() == line)?;
    let from = at.saturating_sub(LINES_BEFORE);
    let to = (at + LINES_AFTER).min(lines.len());
    Some(lines[from..to].join("\n"))
}

pub fn focused(cleaned: &str, most: usize) -> String {
    if cleaned.len() <= most {
        return cleaned.to_owned();
    }
    let Some(error) = around_first_error(cleaned) else {
        return tail(cleaned, most).to_owned();
    };
    let error = head(&error, most / 3);
    let end = tail(cleaned, most - error.len());
    if end.contains(error) {
        return tail(cleaned, most).to_owned();
    }
    format!("{error}\n...\n{end}")
}

#[cfg(test)]
#[path = "failure_text_tests.rs"]
mod tests;
