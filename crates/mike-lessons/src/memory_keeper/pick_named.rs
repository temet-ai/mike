use super::resolve::{OPEN_STATUSES, ThreadFacts};
use super::resolve_text::{names, names_by_folder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    Open(&'a str),
    Closed(&'a str),
    Unclear,
}

fn as_words(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(" {joined} ")
}

fn is_called_a_thread(words: &str, slug: &str) -> bool {
    let slug = slug.to_ascii_lowercase();
    [
        format!(" thread {slug} "),
        format!(" slug {slug} "),
        format!(" {slug} thread "),
        format!(" {slug} work thread "),
    ]
    .iter()
    .any(|phrase| words.contains(phrase.as_str()))
}

pub fn is_named(message: &str, slug: &str) -> bool {
    let (text, name) = (message.to_lowercase(), slug.to_lowercase());
    if slug.contains('-') {
        names(&text, &name)
    } else {
        names_by_folder(&text, &name)
            || is_called_a_thread(&as_words(message), slug) && names(&text, &name)
    }
}

pub fn named<'a>(message: &str, threads: &'a [ThreadFacts], closed: &'a [String]) -> Named<'a> {
    let words = as_words(message);
    let open = |thread: &&ThreadFacts| OPEN_STATUSES.contains(&thread.status.as_str());
    let mut called = threads
        .iter()
        .filter(open)
        .filter(|thread| is_named(message, &thread.slug));
    match (called.next(), called.next()) {
        (Some(only), None) => Named::Open(&only.slug),
        (Some(_), Some(_)) => Named::Unclear,
        _ => closed
            .iter()
            .find(|slug| is_called_a_thread(&words, slug))
            .map_or(Named::Unclear, |slug| Named::Closed(slug)),
    }
}

#[cfg(test)]
#[path = "pick_named_tests.rs"]
mod tests;
