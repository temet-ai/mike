use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::action::{Action, bare_tool};
use super::moment::{Moment, Vocabulary, is_due_ahead_of_its_moment, moment_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    Require,
    Forbid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obligation {
    pub polarity: Polarity,
    pub action: Action,
    pub conditional: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkable {
    pub obligations: Vec<Obligation>,
    pub moment: Option<Moment>,
    pub names: Vec<String>,
    pub can_be_missed: bool,
}

impl Checkable {
    pub fn shows_both(&self) -> bool {
        let shows_it_applied = self
            .obligations
            .iter()
            .any(|obligation| obligation.polarity == Polarity::Require || !obligation.conditional);
        self.moment
            .as_ref()
            .is_some_and(|moment| moment.is_exact() || shows_it_applied)
    }

    pub fn exact_moment(&self) -> Option<&Moment> {
        self.moment.as_ref().filter(|moment| moment.is_exact())
    }

    pub fn names_pattern(&self) -> Option<String> {
        self.exact_moment()?;
        let names: Vec<String> = self.names.iter().map(|name| regex::escape(name)).collect();
        (!names.is_empty()).then(|| names.join("|"))
    }
}

const VERBS: &str = "run|rerun|use|call|invoke|execute|start|launch|try";
const ORDERS: &[&str] = &[
    "answer",
    "ask",
    "build",
    "capture",
    "change",
    "check",
    "close",
    "commit",
    "confirm",
    "create",
    "deploy",
    "fetch",
    "find",
    "finish",
    "fix",
    "give",
    "install",
    "keep",
    "list",
    "look",
    "make",
    "measure",
    "open",
    "pass",
    "print",
    "push",
    "query",
    "reach",
    "read",
    "record",
    "report",
    "reproduce",
    "restart",
    "review",
    "run",
    "search",
    "send",
    "set",
    "show",
    "start",
    "stop",
    "tell",
    "test",
    "time",
    "use",
    "verify",
    "wait",
    "write",
];
const SHORTEST_NAME: usize = 3;
const LEAD_INS: [&str; 7] = ["always", "first", "then", "also", "instead", "only", "just"];

fn pattern(text: &str) -> Option<Regex> {
    Regex::new(text).ok()
}

static NAMED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"`([^`\n]+)`|(?:mcp__[\w-]+__)?[a-z][a-z0-9]*(?:_[a-z0-9]+)+|(?:\./|~/)?scripts/[\w./-]*\w",
    )
});
static MARK: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"§(\d+)§"));
static NEVER: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"(?i)(?:\bnever|(?:^|[,:(]\s*|\b(?:and|but|so|also|please)\s+)(?:don't|do not)|\bmust not|\bmustn't|\bshould not|\bshouldn't|\bavoid)\s+(?:ever\s+)?(?:(?:{VERBS}|running|using|calling|starting|rerunning)\s+)?(?:(?:a|an|the|plain|bare|raw|any|full|whole|your|own)\s+){{0,3}}$"
    ))
});
static INSTEAD_OF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:\binstead of|\brather than|,\s*not|,\s*never)\s+(?:(?:running|using|calling|with|through|via|by|a|an|the|plain|bare|raw|just)\s+){0,3}$",
    )
});
static ORDERED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"(?i)(?:^|[,:(]\s*|\b(?:and|then|always|must|should|first|instead|or|also|please|now|just|only|either|once)\s+)(?:{VERBS})\s+(?:(?:a|an|the|its|your|own|with|only|both|script|tool|command|MCP|\w+'s)\s+){{0,3}}$"
    ))
});
static ORDERED_IN_BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(&format!(
        r"(?i)(?:^|[,:(]\s*|\b(?:and|then|always|must|should|first)\s+)(?:{VERBS})\s[^§.;]{{1,60}}\(\s*$"
    ))
});
static BY_MEANS_OF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:\bwith|\bvia|\bthrough|\busing|\bby running|\bby calling)\s+(?:(?:a|an|the|its|your|own|\w+'s)\s+){0,2}$",
    )
});
static CLAUSE_STARTS: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)[,:(]\s+|\b(?:and|then)\s+"));
static OBLIGES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"(?i)\b(?:must|should|never|always|don't|do not|avoid|make sure|only)\b")
});
static DENIED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"(?i)\b(?:never|not|cannot|no longer)\b|n't\b"));
static LIMITED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"(?i)^\W*(?:\([^)]*\)\s*)?(?:to|over|when|while|unless|without|for|from|in|on|before|after|except|until|by|with|as|at|if|against|inside|here|there|alone|and|or|output|just)\b",
    )
});
static ALSO: LazyLock<Option<Regex>> = LazyLock::new(|| pattern(r"(?i)§\d+§\W*(?:or|and|,|/)\W*$"));

fn says(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(text))
}

fn stands_alone(text: &str, at: &std::ops::Range<usize>) -> bool {
    let before = text[..at.start].chars().next_back();
    let mut after = text[at.end..].chars();
    let next = after.next();
    let joined = |c: char| c.is_alphanumeric() || "/_-:`=".contains(c);
    !before.is_some_and(|c| joined(c) || ".~".contains(c))
        && !next.is_some_and(|c| {
            joined(c) || c == '(' || (c == '.' && after.next().is_some_and(char::is_alphanumeric))
        })
}

pub(super) struct Marked {
    pub text: String,
    pub spans: Vec<String>,
}

pub(super) fn marked(text: &str) -> Marked {
    let mut spans = Vec::new();
    let Some(named) = NAMED.as_ref() else {
        return Marked {
            text: text.to_owned(),
            spans,
        };
    };
    let marked = named.replace_all(text, |found: &Captures<'_>| {
        let whole = found.get(0).map_or(0..0, |whole| whole.range());
        let span = match found.get(1) {
            Some(quoted) => quoted.as_str(),
            None if stands_alone(text, &whole) => &found[0],
            None => return found[0].to_owned(),
        };
        spans.push(span.to_owned());
        format!("§{}§", spans.len() - 1)
    });
    Marked {
        text: marked.into_owned(),
        spans,
    }
}

pub(super) fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    let bytes = text.as_bytes();
    for (at, c) in text.char_indices() {
        let ends = match c {
            '\n' => true,
            '.' | '!' | '?' | ';' => {
                bytes.get(at + 1).is_none_or(u8::is_ascii_whitespace)
                    && !["e.g", "i.e", "etc", "vs"]
                        .iter()
                        .any(|short| text[..at].ends_with(short))
            }
            _ => false,
        };
        if ends {
            found.push(text[from..=at].trim());
            from = at + 1;
        }
    }
    found.push(text[from..].trim());
    found.retain(|sentence| !sentence.is_empty());
    found
}

fn opens_with_an_order(clause: &str) -> bool {
    let first = clause
        .split_whitespace()
        .map(str::to_lowercase)
        .find(|word| !LEAD_INS.contains(&word.as_str()));
    first.is_some_and(|word| ORDERS.contains(&word.as_str()))
}

fn orders_only_what_it_names(first: &str, others: &[&str]) -> bool {
    let Some(starts) = CLAUSE_STARTS.as_ref() else {
        return false;
    };
    let is_named = |clause: &str| {
        clause.contains('§')
            || clause.trim_start().to_lowercase().starts_with("before")
            || !clause.chars().any(char::is_alphabetic)
    };
    let is_no_order = |sentence: &&str| {
        !says(&OBLIGES, sentence) && !starts.split(sentence).any(opens_with_an_order)
    };
    starts.split(first).all(is_named) && others.iter().all(is_no_order)
}

fn can_be_missed(sentences: &[&str], obligations: &[Obligation], moment: Option<&Moment>) -> bool {
    let (Some((first, others)), [only]) = (sentences.split_first(), obligations) else {
        return false;
    };
    only.polarity == Polarity::Require
        && moment.is_some_and(Moment::is_exact)
        && is_due_ahead_of_its_moment(first)
        && orders_only_what_it_names(first, others)
}

fn name_in(span: &str) -> Option<String> {
    let word = span.split_whitespace().next()?;
    let name = bare_tool(word.rsplit('/').next()?);
    let name = name.trim_matches(|c: char| !c.is_alphanumeric());
    (name.len() >= SHORTEST_NAME).then(|| name.to_owned())
}

fn names(spans: &[String]) -> Vec<String> {
    let found: Option<Vec<String>> = spans.iter().map(|span| name_in(span)).collect();
    let mut found = found.unwrap_or_default();
    found.sort();
    found.dedup();
    found
}

fn is_an_order(before: &str) -> bool {
    let Some(starts) = CLAUSE_STARTS.as_ref() else {
        return false;
    };
    let clauses: Vec<&str> = starts.split(before).collect();
    let Some(clause) = clauses
        .iter()
        .rev()
        .find(|clause| clause.chars().any(char::is_alphabetic))
    else {
        return false;
    };
    opens_with_an_order(clause) && !says(&DENIED, clause)
}

fn denied_just_before(before: &str) -> bool {
    let clause = before.rsplit([',', ';', ':']).next().unwrap_or(before);
    says(&DENIED, clause)
}

fn polarity(before: &str) -> Option<Polarity> {
    if says(&NEVER, before) || says(&INSTEAD_OF, before) {
        return Some(Polarity::Forbid);
    }
    let ordered = says(&ORDERED, before)
        || says(&ORDERED_IN_BRACKETS, before)
        || (says(&BY_MEANS_OF, before) && is_an_order(before));
    (ordered && !denied_just_before(before)).then_some(Polarity::Require)
}

fn in_sentence(sentence: &str, spans: &[String]) -> Vec<Obligation> {
    let Some(mark) = MARK.as_ref() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut last: Option<Polarity> = None;
    for at in mark.captures_iter(sentence) {
        let (Some(whole), Some(span)) = (
            at.get(0),
            at[1].parse::<usize>().ok().and_then(|at| spans.get(at)),
        ) else {
            continue;
        };
        let before = &sentence[..whole.start()];
        let named = polarity(before).or(if says(&ALSO, before) { last } else { None });
        last = named;
        if let (Some(polarity), Some(action)) = (named, Action::named_by(span)) {
            found.push(Obligation {
                polarity,
                action,
                conditional: says(&LIMITED, &sentence[whole.end()..]),
            });
        }
    }
    found
}

fn can_be_done(action: &Action, known: &Vocabulary) -> bool {
    match action {
        Action::Tool(name) => known.tools.contains(name),
        Action::Command(_) => true,
    }
}

pub fn read(text: &str, known: &Vocabulary) -> Checkable {
    let marked = marked(text);
    let sentences = sentences(&marked.text);
    let mut obligations: Vec<Obligation> = Vec::new();
    for sentence in &sentences {
        for found in in_sentence(sentence, &marked.spans) {
            if can_be_done(&found.action, known) && !obligations.contains(&found) {
                obligations.push(found);
            }
        }
    }
    let moment = sentences
        .first()
        .and_then(|first| moment_of(first, &marked.spans, known))
        .filter(|moment| {
            !obligations
                .iter()
                .any(|one| moment.is_a_run_of(&one.action))
        });
    Checkable {
        names: names(&marked.spans),
        can_be_missed: can_be_missed(&sentences, &obligations, moment.as_ref()),
        obligations,
        moment,
    }
}

#[cfg(test)]
#[path = "obligation_tests.rs"]
mod tests;
