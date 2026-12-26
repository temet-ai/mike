use crate::lesson_proposer::purpose::stem;

const FEWEST_WORDS: usize = 4;
const NOT: &str = "not";
const DENIALS: [&str; 16] = [
    "not", "no", "never", "dont", "doesnt", "didnt", "cant", "cannot", "wont", "isnt", "arent",
    "wasnt", "couldnt", "shouldnt", "mustnt", "neednt",
];
const TURNS: [&str; 9] = [
    NOT, "avoid", "skip", "stop", "without", "unless", "except", "instead", "only",
];
const FILLER: [&str; 50] = [
    "a", "an", "the", "is", "are", "be", "been", "was", "were", "am", "do", "does", "did", "has",
    "have", "had", "to", "of", "for", "in", "on", "at", "by", "with", "and", "or", "it", "its",
    "this", "that", "these", "those", "you", "your", "we", "our", "i", "my", "me", "they", "them",
    "their", "so", "then", "than", "as", "please", "always", "must", "should",
];

pub(super) fn plain_words(text: &str) -> Vec<String> {
    text.replace(['\'', '\u{2019}'], "")
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) fn words(text: &str) -> Vec<String> {
    plain_words(text)
        .into_iter()
        .filter(|word| !FILLER.contains(&word.as_str()))
        .map(|word| {
            if DENIALS.contains(&word.as_str()) {
                NOT.to_owned()
            } else {
                stem(&word)
            }
        })
        .collect()
}

pub(super) fn is_denial(word: &str) -> bool {
    word == NOT
}

pub struct Said {
    sentences: Vec<Vec<String>>,
}

impl Said {
    pub fn of(prompt: &str) -> Self {
        Self {
            sentences: sentences(prompt)
                .into_iter()
                .filter(|sentence| !sentence.trim_end().ends_with('?'))
                .map(words)
                .filter(|words| !words.is_empty())
                .collect(),
        }
    }

    pub fn states(&self, lesson: &str) -> bool {
        if self.sentences.is_empty() {
            return false;
        }
        let rules: Vec<Vec<String>> = sentences(lesson)
            .into_iter()
            .map(words)
            .filter(|words| !words.is_empty())
            .collect();
        rules.iter().map(Vec::len).sum::<usize>() >= FEWEST_WORDS
            && rules
                .iter()
                .all(|rule| self.sentences.iter().any(|said| opens_with(said, rule)))
    }
}

fn opens_with(said: &[String], rule: &[String]) -> bool {
    said.starts_with(rule) && turns(said) == turns(rule)
}

fn turns(words: &[String]) -> usize {
    words
        .iter()
        .filter(|word| TURNS.contains(&word.as_str()))
        .count()
}

pub(super) fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for line in text.lines() {
        let mut rest = line;
        while let Some(end) = sentence_end(rest) {
            let (sentence, after) = rest.split_at(end);
            found.push(sentence);
            rest = after;
        }
        found.push(rest);
    }
    found
}

fn sentence_end(text: &str) -> Option<usize> {
    text.char_indices()
        .filter(|(_, mark)| matches!(mark, '.' | '!' | '?' | ';'))
        .map(|(at, mark)| at + mark.len_utf8())
        .find(|end| text[*end..].starts_with(char::is_whitespace))
}

#[cfg(test)]
#[path = "said_tests.rs"]
mod tests;
