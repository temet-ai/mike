use std::collections::BTreeSet;

const NUMBERED: [&str; 5] = ["issues", "issue", "pull", "pr", "merge_requests"];

fn digits(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    &text[..end]
}

fn after_hash(token: &str) -> Option<&str> {
    let (_, rest) = token.split_once('#')?;
    Some(digits(rest)).filter(|number| !number.is_empty())
}

pub fn things_named(text: &str) -> BTreeSet<String> {
    let lower = text.to_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || matches!(c, '/' | '(' | ')' | ',' | ':' | '"' | '`'))
        .filter(|token| !token.is_empty())
        .collect();
    let numbered = tokens
        .windows(2)
        .filter(|pair| NUMBERED.contains(&pair[0]))
        .map(|pair| digits(pair[1].trim_start_matches('#')));
    let sessions = tokens
        .iter()
        .filter_map(|token| uuid::Uuid::parse_str(token.trim_end_matches('.')).ok())
        .map(|id| id.to_string());
    tokens
        .iter()
        .filter_map(|token| after_hash(token))
        .chain(numbered)
        .filter(|number| number.len() >= 2)
        .map(|number| format!("#{number}"))
        .chain(sessions)
        .collect()
}

pub fn name_other_things(a: &str, b: &str) -> bool {
    let (a, b) = (things_named(a), things_named(b));
    !a.is_empty() && !b.is_empty() && a.is_disjoint(&b)
}

#[cfg(test)]
#[path = "things_tests.rs"]
mod tests;
