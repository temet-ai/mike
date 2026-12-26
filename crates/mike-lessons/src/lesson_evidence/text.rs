use std::collections::BTreeSet;

const NEGATIONS: [&str; 9] = [
    "never", "not", "no", "don't", "dont", "cannot", "can't", "without", "avoid",
];
const COMMON: [&str; 30] = [
    "the", "a", "an", "of", "and", "for", "to", "in", "on", "with", "is", "are", "be", "it", "its",
    "that", "this", "when", "then", "or", "as", "at", "by", "from", "if", "so", "was", "has",
    "have", "do",
];
const TRIMMED: [char; 20] = [
    '"', '\'', '`', '(', ')', '[', ']', '{', '}', '<', '>', ',', ';', ':', '!', '?', '*', '“', '”',
    '…',
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    pub code: BTreeSet<String>,
    pub paths: BTreeSet<String>,
    pub flags: BTreeSet<String>,
    pub numbers: BTreeSet<String>,
}

impl Details {
    pub fn of(text: &str) -> Self {
        let mut found = Self {
            code: code_spans(text),
            ..Self::default()
        };
        for word in text.split_whitespace().map(trimmed) {
            if is_path(word) {
                found.paths.insert(word.to_lowercase());
            } else if is_flag(word) {
                found.flags.insert(word.to_lowercase());
            } else if is_number(word) {
                found.numbers.insert(word.to_lowercase());
            }
        }
        found
    }

    pub fn all(&self) -> impl Iterator<Item = &String> {
        self.code
            .iter()
            .chain(&self.paths)
            .chain(&self.flags)
            .chain(&self.numbers)
    }

    pub fn len(&self) -> usize {
        self.all().collect::<BTreeSet<_>>().len()
    }

    pub fn is_empty(&self) -> bool {
        self.all().next().is_none()
    }
}

pub fn details_missing_from(text: &str, other: &str) -> Vec<String> {
    let other = squeezed(&other.to_lowercase());
    let found = Details::of(text);
    let missing: BTreeSet<&String> = found
        .all()
        .filter(|detail| !holds(&other, detail))
        .collect();
    missing.into_iter().cloned().collect()
}

pub fn instructions_missing_from(text: &str, other: &str) -> Vec<String> {
    let other = without_placeholder_names(&squeezed(&other.to_lowercase()));
    let found = Details::of(text);
    let missing: BTreeSet<String> = found
        .code
        .iter()
        .chain(&found.paths)
        .chain(&found.flags)
        .map(|detail| without_placeholder_names(detail))
        .filter(|detail| detail.chars().filter(|c| c.is_alphanumeric()).count() > 1)
        .filter(|detail| !holds(&other, detail))
        .collect();
    missing.into_iter().collect()
}

fn without_placeholder_names(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str("<>");
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn holds(text: &str, detail: &str) -> bool {
    text.match_indices(detail).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + detail.len()..].chars().next();
        let starts_a_word = detail.starts_with(|c: char| !c.is_alphanumeric())
            || before.is_none_or(|c| !c.is_alphanumeric());
        let ends_a_word = detail.ends_with(|c: char| !c.is_alphanumeric())
            || after.is_none_or(|c| !c.is_alphanumeric());
        starts_a_word && ends_a_word
    })
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trimmed(word: &str) -> &str {
    word.trim_matches(TRIMMED).trim_end_matches('.')
}

fn code_spans(text: &str) -> BTreeSet<String> {
    text.lines()
        .flat_map(|line| line.split('`').skip(1).step_by(2))
        .map(|span| squeezed(&span.to_lowercase()))
        .filter(|span| !span.is_empty())
        .collect()
}

fn is_path(word: &str) -> bool {
    word.contains('/')
        && !word.contains("//")
        && word.split('/').filter(|part| !part.is_empty()).count() >= 2
        && word
            .chars()
            .all(|c| c.is_alphanumeric() || "/._-~*$@+".contains(c))
        && !word
            .trim_start_matches('~')
            .starts_with(|c: char| c.is_ascii_digit())
        && word
            .chars()
            .any(|c| "._-~*".contains(c) || word.matches('/').count() > 1)
}

fn is_flag(word: &str) -> bool {
    word.strip_prefix("--")
        .or_else(|| word.strip_prefix('-'))
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
}

fn is_number(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".,%:-".contains(c))
}

pub fn content_words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|word| word.trim_matches('\'').to_lowercase())
        .filter(|word| word.chars().count() > 1 && !COMMON.contains(&word.as_str()))
        .collect()
}

pub fn negations(text: &str) -> usize {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| NEGATIONS.contains(&word.to_lowercase().as_str()))
        .count()
}

pub fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
