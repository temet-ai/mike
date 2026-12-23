use crate::lesson_cache::InjectableLesson;

pub const SEEN_BEFORE: &str = " — seen before: ";
pub const LESSON: &str = " · lesson ";
const SENTENCE_CHARS: usize = 240;
const ABBREVIATIONS: [&str; 6] = ["e.g.", "i.e.", "vs.", "cf.", "no.", "approx."];

pub fn entry(topic: &str, lesson: &InjectableLesson) -> String {
    format!(
        "{topic}{SEEN_BEFORE}{}{LESSON}{}",
        first_sentence(&lesson.text),
        lesson.id
    )
}

pub fn topic_of(entry: &str) -> &str {
    entry
        .split_once(SEEN_BEFORE)
        .map_or(entry, |(topic, _)| topic)
}

pub fn names_of(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| topic_of(entry).to_owned())
        .collect()
}

pub fn entry_in(line: &str) -> Option<&str> {
    let described = line.find(SEEN_BEFORE)?;
    let number = line.rfind(LESSON).filter(|at| *at > described)? + LESSON.len();
    let digits = line[number..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    (digits > 0).then(|| &line[..number + digits])
}

fn first_sentence(text: &str) -> String {
    let paragraph = text.trim().split("\n\n").next().unwrap_or_default();
    let words = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
    let sentence = &words[..sentence_end(&words)];
    shortened(sentence.strip_suffix('.').unwrap_or(sentence))
}

fn sentence_end(text: &str) -> usize {
    text.char_indices()
        .filter(|(_, mark)| matches!(mark, '.' | '!' | '?'))
        .map(|(at, _)| at + 1)
        .find(|end| {
            let mut next = text[*end..].chars();
            next.next() == Some(' ')
                && next.next().is_some_and(|first| !first.is_lowercase())
                && !stops_early(&text[..*end])
        })
        .unwrap_or(text.len())
}

fn stops_early(sentence: &str) -> bool {
    let Some((_, last)) = sentence.rsplit_once(' ') else {
        return true;
    };
    let last = last.trim_start_matches(['(', '`', '"']);
    let number = last.trim_end_matches('.');
    let is_number = !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit());
    ABBREVIATIONS.contains(&last.to_lowercase().as_str()) || (is_number && number.len() < 3)
}

fn shortened(sentence: &str) -> String {
    let Some((limit, _)) = sentence.char_indices().nth(SENTENCE_CHARS) else {
        return sentence.to_owned();
    };
    let cut = sentence[..limit].rfind(' ').unwrap_or(limit);
    format!("{}…", sentence[..cut].trim_end())
}

#[cfg(test)]
#[path = "topic_line_tests.rs"]
mod tests;
