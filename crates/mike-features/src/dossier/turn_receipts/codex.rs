use std::sync::LazyLock;

use regex::Regex;

const RUNS_A_COMMAND: &str = "exec_command";

static COMMAND: LazyLock<Regex> = LazyLock::new(|| {
    match Regex::new(
        r#"(?s)\bcmd\s*:\s*(?:`((?:[^`\\]|\\.)*)`|"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)')"#,
    ) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a Codex command: {e}"),
    }
});

fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        let escaped = if letter == '\\' { letters.next() } else { None };
        plain.push(match escaped {
            Some('n') => '\n',
            Some('t') => '\t',
            Some(other) => other,
            None => letter,
        });
    }
    plain
}

pub fn commands_in(script: &str) -> Option<String> {
    let found: Vec<&str> = COMMAND
        .captures_iter(script)
        .filter_map(|found| {
            [1, 2, 3]
                .iter()
                .find_map(|group| found.get(*group))
                .map(|text| text.as_str())
        })
        .collect();
    let all_read = found.len() == script.matches(RUNS_A_COMMAND).count();
    let is_fixed_text = !found.iter().any(|command| command.contains("${"));
    (!found.is_empty() && all_read && is_fixed_text).then(|| {
        found
            .into_iter()
            .map(unescaped)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
