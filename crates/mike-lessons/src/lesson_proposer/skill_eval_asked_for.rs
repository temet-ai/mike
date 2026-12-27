use std::ops::Range;

const REFUSALS: [&str; 8] = [
    "don't", "dont", "not", "never", "without", "stop", "no", "instead",
];
const WORDS_BEFORE: usize = 5;
const TELLS: [&str; 8] = [
    "use", "load", "run", "invoke", "follow", "apply", "start", "launch",
];
const ASKS_ABOUT_IT: [&str; 11] = [
    "how", "what", "why", "does", "did", "is", "was", "which", "when", "where", "if",
];

fn is_name_char(letter: char) -> bool {
    letter.is_alphanumeric() || letter == '-' || letter == '_' || letter == ':'
}

fn whole_mentions(text: &str, name: &str) -> Vec<Range<usize>> {
    text.match_indices(name)
        .map(|(at, found)| at..at + found.len())
        .filter(|at| {
            let before = text[..at.start].chars().next_back();
            let after = text[at.end..].chars().next();
            !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
        })
        .collect()
}

fn is_a_command(before: &str, after: &str) -> bool {
    let Some(before) = before.strip_suffix('/') else {
        return false;
    };
    let opens = |letter: char| letter.is_whitespace() || "`\"'(".contains(letter);
    before.chars().next_back().is_none_or(opens) && !after.starts_with(['/', '.'])
}

fn is_called_a_skill(before: &str, after: &str) -> bool {
    let quotes = |letter: char| "`\"'*/: ".contains(letter);
    let word_after = after.trim_start_matches(quotes);
    let is_skill_after = word_after
        .strip_prefix("skill")
        .is_some_and(|rest| !rest.starts_with(|letter: char| letter.is_alphanumeric()));
    let word_before = before.trim_end_matches(quotes);
    is_skill_after || word_before.ends_with(" skill") || word_before == "skill"
}

fn last_sentence(before: &str) -> &str {
    let ends = |letter: char| ".\n;!?".contains(letter);
    before.rsplit(ends).next().unwrap_or(before)
}

fn words(sentence: &str) -> Vec<&str> {
    sentence
        .split_whitespace()
        .map(|word| word.trim_matches(|letter: char| !letter.is_alphanumeric()))
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_told(before: &str) -> bool {
    let sentence = last_sentence(before);
    let words = words(sentence);
    let near = || words.iter().rev().take(WORDS_BEFORE);
    let opens_the_message = sentence.trim() == "/" && before.trim() == "/";
    let is_refused = near().any(|word| REFUSALS.contains(word) || word.ends_with("n't"));
    let opening = words.first().and_then(|word| word.split('\'').next());
    let is_about_it = opening.is_some_and(|word| ASKS_ABOUT_IT.contains(&word));
    let is_asked = opens_the_message || near().any(|word| TELLS.contains(word));
    is_asked && !is_refused && !is_about_it
}

pub fn asks_for(message: &str, skill: &str) -> bool {
    let text = message.to_ascii_lowercase();
    let whole = skill.to_ascii_lowercase();
    let short = whole.rsplit(':').next().unwrap_or(&whole).to_owned();
    [whole.as_str(), short.as_str()]
        .into_iter()
        .filter(|name| !name.is_empty())
        .flat_map(|name| whole_mentions(&text, name))
        .any(|at| {
            let (before, after) = (&text[..at.start], &text[at.end..]);
            (is_a_command(before, after) || is_called_a_skill(before, after)) && is_told(before)
        })
}

pub fn only_one_asked_for<'a>(
    message: &str,
    skills: impl Iterator<Item = &'a str>,
) -> Option<&'a str> {
    let mut asked = skills.filter(|skill| asks_for(message, skill));
    asked.next().filter(|_| asked.next().is_none())
}

#[cfg(test)]
#[path = "skill_eval_asked_for_tests.rs"]
mod tests;
