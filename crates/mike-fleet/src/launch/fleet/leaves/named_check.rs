const PROGRAMS: [&str; 26] = [
    "bash", "bun", "cargo", "cd", "curl", "deno", "docker", "git", "go", "gradle", "just", "make",
    "mike", "node", "npm", "npx", "pnpm", "psql", "pytest", "python", "python3", "rg", "sh",
    "test", "uv", "yarn",
];
const EXPECTS_FAILURE: [&str; 7] = [
    "fail", "refus", "non-zero", "nonzero", "exit 1", "exits 1", "reject",
];

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_command(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    let is_plain = first
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
    let runnable = first.starts_with("./")
        || first.starts_with("scripts/")
        || std::path::Path::new(first)
            .extension()
            .is_some_and(|kind| kind == "sh");
    let script = is_plain && first.contains('/') && runnable;
    script || (PROGRAMS.contains(&first) && words.next().is_some())
}

fn quoted(check: &str) -> Vec<String> {
    check
        .split('`')
        .skip(1)
        .step_by(2)
        .map(one_line)
        .filter(|span| is_command(span))
        .collect()
}

pub fn named_commands(check: &str) -> Vec<String> {
    let spans = quoted(check);
    if !spans.is_empty() {
        let prose: String = check.split('`').step_by(2).collect::<Vec<_>>().join(" ");
        let prose = prose.to_ascii_lowercase();
        if EXPECTS_FAILURE.iter().any(|word| prose.contains(word)) {
            return Vec::new();
        }
        return spans;
    }
    let whole = one_line(check);
    let sentence = whole.ends_with('.') || whole.contains(", ") || whole.contains(". ");
    if is_command(&whole) && !sentence {
        vec![whole]
    } else {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runs {
    Exactly,
    Within,
    Masked,
    No,
}

pub fn runs(ran: &str, named: &str) -> Runs {
    let (ran, named) = (one_line(ran), one_line(named));
    if named.is_empty() {
        return Runs::No;
    }
    if ran == named {
        return if hides_the_exit("", &ran) {
            Runs::Masked
        } else {
            Runs::Exactly
        };
    }
    let Some(at) = ran.find(&named) else {
        return Runs::No;
    };
    let (before, after) = (&ran[..at], &ran[at + named.len()..]);
    let whole_words = before.is_empty() || before.ends_with(|c: char| " ;&|(".contains(c));
    let ends_whole = after.is_empty() || after.starts_with(|c: char| " ;&|)".contains(c));
    if !whole_words || !ends_whole {
        return Runs::No;
    }
    let more_follows = after.contains("&&");
    if more_follows || hides_the_exit(before, &ran[at..]) || before.trim_end().ends_with('!') {
        Runs::Masked
    } else {
        Runs::Within
    }
}

fn hides_the_exit(before: &str, from_here: &str) -> bool {
    let from_here = from_here.replace("2>&1", "");
    let guarded = before.contains("pipefail") || from_here.starts_with("set -o pipefail");
    let unquoted: String = from_here.split(['\'', '"']).step_by(2).collect();
    unquoted.contains("||") || (!guarded && (unquoted.contains('|') || unquoted.contains(';')))
}

#[cfg(test)]
#[path = "named_check_tests.rs"]
mod tests;
