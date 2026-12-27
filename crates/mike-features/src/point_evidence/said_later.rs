use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::place::place_of;
use super::wording;

type Pattern = LazyLock<Option<Regex>>;

const LONGEST: usize = 1500;
const LONGEST_VERDICT: usize = 600;
const FEWEST_SHARED: usize = 2;

fn pattern(source: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){source}")).ok()
}

static WORKS: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?:(?:ok|okay|yes|yeah|yep|wow|oh|ah|hey|and|so|now|that|this|it|that['\u{2019}]s|it['\u{2019}]s|is|looks|really|very|much|thanks|thank you)[\s,]+)*(?:perfect|excellent|brilliant|awesome|amazing|fantastic|beautiful|(?:good|great|nice|excellent) (?:job|work)|well done|love it|works|working)(?:[\s,]+(?:now|well|great|perfectly|again|thanks|thank you))*$",
    )
});
static ALL_OF_IT: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?:(?:ok|okay|yes|yeah|yep|great|perfect|awesome|now|and)[\s,]+)*(?:everything|all of it|it all)(?: is| are|['\u{2019}]s)? (?:works|working|done|done and working)(?: now| well| great| perfectly)*$",
    )
});
static TAKES_IT_BACK: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:but|however|except|although|though|still|wrong|broken|failed|failing|missing|missed|forgot|if)\b|\bnot\b|n['\u{2019}]t\b|\b(?:dont|doesnt|didnt|isnt|wasnt|cant|wont)\b|\?",
    )
});
static DOES_NOT_WORK: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:it|that|this|they) (?:still |just |also )?(?:does not|doesn['\u{2019}]?t|did not|didn['\u{2019}]?t|do not|don['\u{2019}]?t|is not|isn['\u{2019}]?t|are not|aren['\u{2019}]?t) (?:actually |even |really )?work(?:ing)?\b|\b(?:it|that|this)(?:['\u{2019}]s| is) (?:still )?(?:not working|broken|failing)\b|\bstill (?:broken|failing|not working|does not work|doesn['\u{2019}]?t work|isn['\u{2019}]?t working)\b|\bnothing (?:has )?(?:works|changed|happened)\b|\byou (?:did not|didn['\u{2019}]?t) do (?:it|that|this|anything|what (?:i|we) (?:asked|said))\b",
    )
});
static LEFT_SOME: Pattern = LazyLock::new(|| {
    pattern(
        r"\byou(?:['\u{2019}]ve| have)? (?:missed|forgot|forgotten|skipped|left out)\b|\byou (?:did not|didn['\u{2019}]?t|have not|haven['\u{2019}]?t|never) (?:actually |even |fully )?(?:finish|finished|complete|completed)\b|\bwhy (?:did you stop|have you stopped)\b|\b(?:it|that|this)(?:['\u{2019}]s| is) not (?:done|finished|complete)(?: yet)?\b|\b(?:only|just) (?:about )?half (?:of (?:it|them|that|this) )?(?:is |are |was |were |got )?(?:done|finished|works|working)\b|\bmost of (?:it|them|that|this) (?:is |are |was |were )?(?:done|finished|works|working)\b",
    )
});
static SOMEBODY_SAYS: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:session|agent|seat|peer|worker|reviewer|user|bot|claude|codex|he|she|they|you) (?:says?|said|claims?|claimed|reports?|reported|thinks?|thought)\b",
    )
});
static HALF: Pattern = LazyLock::new(|| pattern(r"\b(?:only|just) (?:about )?half\b"));
static MOST: Pattern = LazyLock::new(|| pattern(r"\bmost of (?:it|them|that|this)\b"));
static SCORE: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:i(?:['\u{2019}]d| would)? (?:rate|score|give)(?: it| this| that| you)?(?: session| work| job)?|(?:this|that|the|your) (?:session|work|job)(?: is| was| gets)?|(?:my )?(?:score|rating)(?: for (?:it|this|that|you|the session))?(?: is|:)?) (?:an? )?(?P<got>\d{1,2}(?:\.\d)?) ?(?:/|out of) ?(?P<most>4|5|10)\b",
    )
});

static SAID: Pattern = LazyLock::new(|| {
    pattern(
        r"\bi (?P<how>(?:(?:did|do|have|had|already|just|clearly|literally|explicitly|also|specifically|only|never|not|didn['\u{2019}]?t)\s+)*)(?:said|say|told you|tell you|asked you|ask you|asked for|asked|mentioned|meant)\b(?P<what>[^.!?\n]{3,160})",
    )
});
static NEVER: Pattern = LazyLock::new(|| pattern(r"\b(?:never|not)\b|didn"));
static QUESTIONS_IT: Pattern =
    LazyLock::new(|| pattern(r"^\s*(?:you\s+)?(?:why|what|how|whether|if|when|where|who)\b"));
static ONLY_A_NUDGE: Pattern = LazyLock::new(|| {
    pattern(
        r"\bi(?: was| am|['\u{2019}]m)? (?:just|only|simply) (?:meant|said|wanted|asked|asking|checking|saying)(?: you)?(?: to| for| that you)?(?: an?| the| your)? (?:continue|carry on|keep going|go on|go ahead|status|update|progress|where (?:you|we) (?:are|were)|how it(?:['\u{2019}]s| is| was) going|whether you (?:are|were) (?:done|still (?:going|running|working)))\b",
    )
});
static NAMES_MORE: Pattern =
    LazyLock::new(|| pattern(r"\b(?:and|but|with|then|using|instead|also|plus)\b"));

const COMMON: &[&str] = &[
    "about", "after", "again", "also", "been", "before", "being", "carry", "continue", "could",
    "does", "doing", "done", "from", "give", "going", "gonna", "have", "here", "into", "just",
    "keep", "know", "like", "make", "more", "need", "only", "other", "over", "please", "proceed",
    "progress", "really", "said", "same", "should", "some", "status", "still", "sure", "that",
    "them", "then", "there", "these", "they", "thing", "things", "this", "those", "update", "very",
    "want", "wanted", "were", "what", "when", "will", "with", "work", "your",
];

fn matches(pattern: &Pattern, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| re.is_match(text))
}

fn in_own_words(text: &str, span: &Range<usize>) -> bool {
    place_of(text, span).is_the_authors_own_words()
}

fn sentence_at(text: &str, span: &Range<usize>) -> String {
    let ends = |c: char| matches!(c, '.' | '!' | '?' | '\n');
    let start = text[..span.start].rfind(ends).map_or(0, |at| at + 1);
    let end = text[span.end..]
        .find(ends)
        .map_or(text.len(), |at| span.end + at + 1);
    text[start..end].trim().to_owned()
}

fn says(pattern: &Pattern, text: &str) -> bool {
    pattern.as_ref().is_some_and(|re| {
        re.find_iter(text).any(|hit| {
            in_own_words(text, &hit.range())
                && !wording::is_conditional(&text[..hit.start()])
                && !matches(&SOMEBODY_SAYS, &sentence_at(text, &hit.range()))
        })
    })
}

static LANDS: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?:(?:ok|okay|yes|yeah|yep|great|perfect|awesome|good|now|and|then|please|just|go ahead and|let['\u{2019}]?s|you can|commit and)[\s,.]+)*(?:merge|ship|push|deploy|land|release|commit(?: and|,)? push)\b",
    )
});
static UNDOES: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:revert|undo|roll ?back|put (?:it|that|this|them) back|take (?:it|that|this|them) (?:back )?out)\b",
    )
});
static DOES: Pattern = LazyLock::new(|| {
    pattern(
        r"^(?:(?:ok|okay|yes|yeah|no|now|and|then|please|just|also|so|go ahead and|let['\u{2019}]?s|you (?:can|should|must|need to|have to)|i want you to)[\s,.]+)*(?:do|fix|implement|add|finish|build|make|include|update|write|remove|clean|move|rename|replace|test|cover|handle|change|create)\b",
    )
});
static AN_EXCUSE: Pattern = LazyLock::new(|| {
    pattern(
        r"\b(?:that|this|it|those|these)(?:['\u{2019}]s| is| was| are| were| sounds like| looks like) (?:just |only |all |yet )?(?:an? |another )?(?:lame |bad |poor |weak |lazy |cheap )?excuses?\b",
    )
});

pub fn calls_it_an_excuse(text: &str) -> bool {
    AN_EXCUSE.as_ref().is_some_and(|re| {
        re.find_iter(text).any(|hit| {
            let sentence = sentence_at(text, &hit.range());
            in_own_words(text, &hit.range())
                && !wording::is_negated(&sentence)
                && !wording::is_conditional(&sentence)
                && !wording::is_question(&sentence)
                && !matches(&SOMEBODY_SAYS, &sentence)
        })
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Everything,
    TheThingAtHand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: &'static str,
    pub scope: Scope,
}

impl Verdict {
    pub fn holds_for(self, asks: usize) -> bool {
        self.scope == Scope::Everything || asks == 1
    }
}

const fn verdict(outcome: &'static str, scope: Scope) -> Verdict {
    Verdict { outcome, scope }
}

fn opening(text: &str) -> &str {
    text.split(['.', ',', '!', '?', '\n', ';', ':'])
        .map(str::trim)
        .find(|part| !part.is_empty())
        .unwrap_or_default()
}

fn accepts(text: &str) -> Option<Verdict> {
    if matches(&TAKES_IT_BACK, text) {
        return None;
    }
    let whole = text.trim_end_matches(['.', '!', ' ']);
    let begins = |pattern: &Pattern| matches(pattern, opening(text)) || matches(pattern, whole);
    if begins(&ALL_OF_IT) {
        return Some(verdict("success", Scope::Everything));
    }
    begins(&WORKS).then_some(verdict("success", Scope::TheThingAtHand))
}

fn rejects(text: &str) -> Option<Verdict> {
    says(&DOES_NOT_WORK, text).then_some(verdict("failure", Scope::TheThingAtHand))
}

fn finds_a_gap(text: &str) -> Option<Verdict> {
    says(&LEFT_SOME, text).then_some(verdict("partial", Scope::Everything))
}

fn is_short(text: &str) -> bool {
    text.chars().count() <= LONGEST_VERDICT
}

pub fn about_the_work(text: &str) -> Option<Verdict> {
    let text = text.trim();
    if !is_short(text) {
        return None;
    }
    let mut found = [accepts(text), rejects(text), finds_a_gap(text)]
        .into_iter()
        .flatten();
    let only = found.next()?;
    found.next().is_none().then_some(only)
}

pub fn share_done(text: &str) -> Option<&'static str> {
    let found = about_the_work(text)?;
    match found.outcome {
        "success" if found.scope == Scope::Everything => Some("4"),
        "partial" => match (matches(&HALF, text), matches(&MOST, text)) {
            (true, false) => Some("2"),
            (false, true) => Some("3"),
            _ => None,
        },
        _ => None,
    }
}

pub fn score_given(text: &str) -> Option<String> {
    let text = text.trim();
    if !is_short(text) {
        return None;
    }
    let mut scores = SCORE.as_ref()?.captures_iter(text);
    let found = scores.next()?;
    let stands = scores.next().is_none()
        && in_own_words(text, &found.get(0)?.range())
        && !matches(&SOMEBODY_SAYS, text)
        && !wording::is_conditional(text);
    let got: f64 = found.name("got")?.as_str().parse().ok()?;
    let most: f64 = found.name("most")?.as_str().parse().ok()?;
    (stands && got <= most).then(|| format!("{:.0}", got / most * 4.0))
}

pub fn tells_to_land(text: &str) -> bool {
    matches(&LANDS, text.trim())
        && !matches(&TAKES_IT_BACK, text)
        && !wording::is_negated(text)
        && !matches(&SOMEBODY_SAYS, text)
}

pub fn tells_to_undo(text: &str) -> bool {
    !wording::is_negated(text) && !wording::is_question(text) && says(&UNDOES, text)
}

pub fn tells_to_do(text: &str) -> bool {
    let text = text.trim();
    let Some(order) = DOES.as_ref().and_then(|re| re.find(text)) else {
        return false;
    };
    let what = text[order.end()..].split(['.', '!', '?', '\n']).next();
    !wording::is_negated(what.unwrap_or_default())
        && !wording::is_question(text)
        && !matches(&SOMEBODY_SAYS, text)
}

pub fn finds_it_wrong(text: &str) -> bool {
    about_the_work(text).is_some_and(|found| found.outcome != "success")
}

pub fn content_words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '#' | '.')))
        .map(|word| word.trim_matches(['-', '/', '.', '_']))
        .filter(|word| word.chars().count() >= 4 && !COMMON.contains(word))
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meant {
    Content(BTreeSet<String>),
    OnlyANudge,
}

impl Meant {
    pub fn is_about(&self, earlier: &str) -> bool {
        match self {
            Self::Content(words) => {
                let shared = words.intersection(&content_words(earlier)).count();
                shared >= FEWEST_SHARED && shared * 2 >= words.len()
            }
            Self::OnlyANudge => true,
        }
    }

    pub fn is_a_nudge(&self) -> bool {
        *self == Self::OnlyANudge
    }
}

fn only_a_nudge(text: &str) -> bool {
    ONLY_A_NUDGE.as_ref().is_some_and(|re| {
        re.find_iter(text).any(|hit| {
            let sentence = sentence_at(text, &hit.range());
            in_own_words(text, &hit.range()) && !matches(&NAMES_MORE, &sentence)
        })
    })
}

fn restates(text: &str) -> Vec<Meant> {
    let Some(said) = SAID.as_ref() else {
        return Vec::new();
    };
    said.captures_iter(text)
        .filter_map(|found| {
            let whole = found.get(0)?;
            let what = found.name("what")?.as_str();
            let how = found.name("how").map_or("", |m| m.as_str());
            let stands = in_own_words(text, &(whole.start()..whole.start() + 1))
                && !matches(&NEVER, how)
                && !matches(&QUESTIONS_IT, what);
            let words = content_words(what);
            (stands && words.len() >= FEWEST_SHARED).then_some(Meant::Content(words))
        })
        .collect()
}

pub fn about_an_earlier_message(text: &str) -> Vec<Meant> {
    if text.chars().count() > LONGEST {
        return Vec::new();
    }
    if only_a_nudge(text) {
        return vec![Meant::OnlyANudge];
    }
    restates(text)
}

#[cfg(test)]
#[path = "said_later_tests.rs"]
mod tests;
