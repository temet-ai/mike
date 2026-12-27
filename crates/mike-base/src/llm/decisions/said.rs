use std::sync::LazyLock;

use regex::Regex;

use super::operator_text::typed_by_operator;

const PASTED: &str = "<pasted_content";
const PASTED_END: &str = "</pasted_content>";
const FENCE: &str = "```";

static QUOTED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r#""[^"\n]*"|\u{201c}[^\u{201d}\n]*\u{201d}"#));
static ASKS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"^\W*(and |but |so |ok |okay )?((do|have) (i|you|we|they)|(did|does|has|is|are|was|were|can|could|will|would|should) (i|you|we|they|he|she|it|this|that|these|those|the|there|any|all|my|your|our)|why|what|how|when|where|which|who)\b",
    )
});
static HEDGED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(if|unless|when|whenever|whether|until|once|before|should|could|would|will|might|may|maybe|perhaps|probably|think|suppose|make sure)\b",
    )
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    pub text: String,
    pub asks: bool,
}

pub fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

pub fn found(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

fn without_pasted(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, pasted)) = rest.split_once(PASTED) {
        kept.push_str(before);
        rest = pasted.split_once(PASTED_END).map_or("", |(_, after)| after);
    }
    kept.push_str(rest);
    kept
}

fn without_quoted(text: &str) -> String {
    let outside: Vec<&str> = text.split(FENCE).step_by(2).collect();
    let lines: Vec<&str> = outside
        .iter()
        .flat_map(|part| part.lines())
        .filter(|line| !line.trim_start().starts_with('>'))
        .collect();
    let lines = lines.join("\n");
    match QUOTED.as_ref() {
        Some(quoted) => quoted.replace_all(&lines, " ").into_owned(),
        None => lines,
    }
}

pub fn own_words(text: &str) -> Option<String> {
    let typed = typed_by_operator(&without_pasted(text))?;
    let own = without_quoted(&typed);
    let own = own.trim();
    (!own.is_empty()).then(|| own.to_owned())
}

fn sentence(text: &str, ended_with: Option<char>) -> Option<Sentence> {
    let text = text.trim();
    if !text.chars().any(char::is_alphanumeric) {
        return None;
    }
    Some(Sentence {
        text: text.to_owned(),
        asks: ended_with == Some('?') || found(&ASKS, text),
    })
}

pub fn sentences(words: &str) -> Vec<Sentence> {
    let mut all = Vec::new();
    let mut start = 0;
    let mut letters = words.char_indices().peekable();
    while let Some((at, letter)) = letters.next() {
        let next_is_space = letters.peek().is_none_or(|(_, next)| next.is_whitespace());
        let ends = letter == '\n' || (matches!(letter, '.' | '!' | '?' | ';') && next_is_space);
        if ends {
            all.extend(sentence(&words[start..at], Some(letter)));
            start = at + letter.len_utf8();
        }
    }
    all.extend(sentence(&words[start..], None));
    all
}

pub fn is_hedged(text: &str) -> bool {
    found(&HEDGED, text)
}

#[cfg(test)]
#[path = "said_tests.rs"]
mod tests;
