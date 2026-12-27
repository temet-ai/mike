use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Commit,
    Change,
    Version,
    Name,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Commit, Self::Change, Self::Version, Self::Name];

    pub fn code(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Change => "change",
            Self::Version => "version",
            Self::Name => "name",
        }
    }
}

const SHORTEST_COMMIT: usize = 7;
const LONGEST_COMMIT: usize = 40;
const SHORTEST_NAME: usize = 4;
const LONGEST_EXTENSION: usize = 5;
const MOST_DIGITS: usize = 9;
const PAGES_OF_CHANGES: [&str; 3] = ["pull", "issues", "merge_requests"];
const NAMES_A_CHANGE: [&str; 9] = [
    "pr", "prs", "mr", "mrs", "request", "requests", "issue", "issues", "ticket",
];

type Mention = (Kind, String);

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || "_-./:#!".contains(c)))
        .flat_map(|token| token.split(".."))
        .map(|token| {
            token
                .trim_start_matches(['.', ':', '-', '/'])
                .trim_end_matches(['.', ':', '-', '/', '!', '#'])
        })
        .filter(|token| !token.is_empty())
}

fn is_a_number(text: &str) -> bool {
    (1..=MOST_DIGITS).contains(&text.len()) && text.bytes().all(|one| one.is_ascii_digit())
}

fn change(number: &str) -> Option<Mention> {
    let number = number.trim_start_matches('0');
    is_a_number(number).then(|| (Kind::Change, number.to_owned()))
}

fn is_a_commit(token: &str) -> bool {
    (SHORTEST_COMMIT..=LONGEST_COMMIT).contains(&token.len())
        && token.bytes().all(|one| one.is_ascii_hexdigit())
        && token.bytes().any(|one| one.is_ascii_digit())
        && token.bytes().any(|one| one.is_ascii_alphabetic())
}

fn version(token: &str) -> Option<Mention> {
    let named = token.strip_prefix(['v', 'V']).unwrap_or(token);
    let (numbers, _) = named.split_once('-').unwrap_or((named, ""));
    let parts: Vec<&str> = numbers.split('.').collect();
    let is_one = parts.len() == 3 && parts.iter().all(|part| is_a_number(part));
    is_one.then(|| (Kind::Version, named.to_lowercase()))
}

fn has_an_extension(token: &str) -> bool {
    token.rsplit_once('.').is_some_and(|(base, extension)| {
        base.len() > 1
            && (1..=LONGEST_EXTENSION).contains(&extension.len())
            && extension.bytes().all(|one| one.is_ascii_lowercase())
    })
}

fn is_joined(token: &str) -> bool {
    let humps = token
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
    humps || token.contains('_') || token.contains("::") || has_an_extension(token)
}

fn name(token: &str) -> Option<Mention> {
    let whole = match token.rsplit_once(':') {
        Some((before, line)) if is_a_number(line) => before,
        _ => token,
    };
    let last = whole.rsplit('/').next().unwrap_or(whole);
    let named = if is_joined(last) {
        last
    } else if is_joined(whole) || whole.matches('/').count() > 1 {
        whole
    } else {
        return None;
    };
    let is_one = named.len() >= SHORTEST_NAME && named.chars().any(char::is_alphabetic);
    is_one.then(|| (Kind::Name, named.to_lowercase()))
}

fn in_a_link(link: &str) -> Option<Mention> {
    let parts: Vec<&str> = link.split('/').collect();
    parts.windows(2).find_map(|pair| match pair {
        [page, number] if PAGES_OF_CHANGES.contains(page) => change(number),
        ["commit", id] if is_a_commit(id) => Some((Kind::Commit, id.to_lowercase())),
        _ => None,
    })
}

fn mention(token: &str, before: &str) -> Option<Mention> {
    if token.contains("://") {
        return in_a_link(token);
    }
    if let Some((_, number)) = token.rsplit_once(['#', '!']) {
        return change(number);
    }
    if is_a_number(token) {
        let before = before.to_lowercase();
        return NAMES_A_CHANGE
            .contains(&before.as_str())
            .then(|| change(token))
            .flatten();
    }
    if is_a_commit(token) {
        return Some((Kind::Commit, token.to_lowercase()));
    }
    version(token).or_else(|| name(token))
}

fn is_the_same(kind: Kind, one: &str, other: &str) -> bool {
    match kind {
        Kind::Commit => one.starts_with(other) || other.starts_with(one),
        _ => one == other,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mentions([BTreeSet<String>; Kind::ALL.len()]);

impl Mentions {
    pub fn of(text: &str) -> Self {
        let mut found = Self::default();
        let mut before = "";
        for token in tokens(text) {
            if let Some((kind, named)) = mention(token, before) {
                found.0[kind as usize].insert(named);
            }
            before = token;
        }
        found
    }

    pub fn all(&self, kind: Kind) -> impl Iterator<Item = &str> {
        self.0[kind as usize].iter().map(String::as_str)
    }

    pub fn has(&self, kind: Kind, named: &str) -> bool {
        self.all(kind).any(|one| is_the_same(kind, one, named))
    }
}

#[cfg(test)]
#[path = "mentions_tests.rs"]
mod tests;
