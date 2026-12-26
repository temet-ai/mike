use std::sync::LazyLock;

use regex::Regex;

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

static NEGATION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(don['\u{2019}]?t|do not|never|not|no|without|stop|cannot|can['\u{2019}]?t|won['\u{2019}]?t|shouldn['\u{2019}]?t|didn['\u{2019}]?t|hold (off|on|the))\b",
    )
});
static CONDITION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b(if|when|once|unless|until|after|before|as soon as|provided|only)\b")
});
static SOMEBODY_ELSE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(if|when|once|whether) (a|an|the|another|any|some|that|this|every) (other )?(session|agent|seat|peer|worker|user|person|bot|reviewer)\b|\b(it|they|he|she|session|sessions|agent|agents|claude|codex|worker|seat) (will|would|can|could|may|might|should|says?|said|did|does|do|has|have|had|is|was)\b",
    )
});
static PAST: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b(did|was|were|had|already|yesterday|earlier|last time|used to)\b")
});
static FIRST_PERSON: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b(i|i['\u{2019}](m|ll|ve|d)|we|we['\u{2019}](re|ll|ve|d)|my|our)\b")
});
static GRANT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(go ahead|you can|you may|feel free|please|yes|ok|okay|approved|you have my|just do it|no need to ask|don['\u{2019}]?t ask|do not ask|stop asking|without asking)\b",
    )
});

fn found(pattern: &LazyLock<Option<Regex>>, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

pub fn is_negated(text: &str) -> bool {
    found(&NEGATION, text)
}

pub fn is_conditional(text: &str) -> bool {
    found(&CONDITION, text)
}

pub fn is_about_somebody_else(text: &str) -> bool {
    found(&SOMEBODY_ELSE, text)
}

pub fn is_past(text: &str) -> bool {
    found(&PAST, text)
}

pub fn is_first_person(text: &str) -> bool {
    found(&FIRST_PERSON, text)
}

pub fn grants(text: &str) -> bool {
    found(&GRANT, text)
}

pub fn is_question(text: &str) -> bool {
    text.trim_end().ends_with('?')
}

pub fn condition_in(text: &str) -> Option<String> {
    let found = CONDITION.as_ref()?.find(text)?;
    let rest = text.get(found.start()..)?;
    let end = rest
        .find([',', ';', '.', '!', '?', '\n'])
        .unwrap_or(rest.len());
    let clause = rest.get(..end)?.trim();
    (!clause.is_empty()).then(|| clause.chars().take(120).collect())
}
