use std::sync::LazyLock;

use regex::Regex;

use super::cues::Fact;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    Asked,
    Denied,
    Planned,
    ByAnother,
    Earlier,
    LookedUp,
    Done,
    Mentioned,
}

impl Stance {
    pub const ALL: [Self; 8] = [
        Self::Asked,
        Self::Denied,
        Self::Planned,
        Self::ByAnother,
        Self::Earlier,
        Self::LookedUp,
        Self::Done,
        Self::Mentioned,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Denied => "denied",
            Self::Planned => "planned",
            Self::ByAnother => "by_another",
            Self::Earlier => "earlier",
            Self::LookedUp => "looked_up",
            Self::Done => "done",
            Self::Mentioned => "mentioned",
        }
    }
}

const FEW_WORDS: &str = r"(?:\s+[\w'#-]+){0,3}\s+";
const OFFERS: &str = r"\?$|\b(?:want me to|shall i|should i|would you like|let me know if|if you (?:want|like|agree))\b";
const DENIES: &str = r"(?:\b(?:not|never|nothing|none|no|without|cannot)|n't)";
const MODALS: &str = r"\b(?:will|i'll|we'll|should|must|can|going to|plan to|ready to|needs? to|has to|have to|still to)";
const CONDITIONS: &str = r"\b(?:once|until|if|unless|ready for|waiting for|pending)";
const UNFINISHED: &str =
    r"\b(?:pending|running|in progress|queued|waiting|blocked|outstanding|on hold)\b";
const OTHERS: &str = r"(?:you|they|he|she|someone|somebody|(?:a |my |your )?(?:colleague|teammate)|dependabot|another \w+|(?:the|an) other \w+)";
const EARLIER: &str = r"\b(?:already|previously|earlier|yesterday|last (?:night|week|time|turn)|before this|at the start)\b";

const SHIPPING: &str = r"(?:commit(?:s|ted|ting)?|push(?:es|ed|ing)?|merg(?:e|es|ed|ing)|deploy(?:s|ed|ing|ment)?|releas(?:e|es|ed|ing)|ship(?:s|ped|ping)?|publish(?:es|ed|ing)?|land(?:s|ed)|roll(?:s|ed|ing)? out|went out|go(?:es)? live|(?:is|are|now) live|(?:open(?:s|ed)?|creat(?:e|es|ed)|rais(?:e|es|ed)) (?:a |the |an )?(?:draft )?(?:pr|mr|pull request|merge request))\b";
const SHIPPED: &str = r"(?:committed|pushed|merged|deployed|released|shipped|published|landed|rolled out|went out|(?:is|are|now) live|(?:opened|created|raised) (?:a |the |an )?(?:draft )?(?:pr|mr|pull request|merge request))\b";
const TO_SHIP: &str = r"(?:commit|push|merge|deploy|release|ship|publish|land|roll (?:it |this )?out|go live|open (?:a |the )?(?:draft )?(?:pr|mr|pull request|merge request))\b";
const NOT_SHIPPED: &str = r"\b(?:unpushed|uncommitted|unmerged|undeployed|unreleased)\b";
const SEEN_SHIPPED: &str =
    r"\b(?:shows?|says?|according to|status|history|logs?|currently|looked at|found that|i see)\b";

const CHECKING: &str = r"(?:tests?|tested|suite|builds?|built|clippy|lint(?:s|ed)?|typechecks?|type checks?|checks?|checked|ci|nextest|pytest|vitest|rustfmt|gate|verif(?:y|ied)|confirmed|compiles|compiled)\b";
const CHECK_RESULT: &str = r"\b(?:(?:tests?|suite|builds?|clippy|lint|typechecks?|type checks?|checks?|ci|nextest|pytest|vitest|rustfmt|gate)\b.{0,60}\b(?:pass(?:ed|es)?|green|clean|succeed(?:ed|s)|fail(?:ed|s)?)|\d+(?: ?/ ?\d+| of \d+)? (?:\w+ )?(?:tests? |checks? |specs? )?(?:pass(?:ed)?|failed|green)|(?:ran|re-ran) (?:\w+ ){0,3}(?:tests?|suite|builds?|clippy|lint|checks?)|(?:builds|compiles|compiled|built) (?:cleanly|clean|fine|without)|exit code \d+)\b";
const RUNS_A_CHECK: &str =
    r"(?:run|ran|re-?run|running|test|tested|testing|check|checked|verify|verified|build|built)\b";
const TO_CHECK: &str = r"(?:run|re-?run|test|check|verify|build|pass|be (?:green|run|tested|checked|verified|built))\b";
const LEFT_UNCHECKED: &str = r"\b(?:untested|unverified|unchecked)\b|\bno (?:tests?|checks?|builds?) (?:was|were|have been|has been)? ?(?:run|ran)\b";
const SEEN_A_STATUS: &str = r"\b(?:queue|inbox|dashboard|status|history|according to|backlog|mail|calendar|release page|ci|github actions|workflow|pipeline)\b";
const NOTHING_WRONG: &str =
    r"\b(?:no|without|zero|0) (?:\w+ )?(?:errors?|warnings?|failures?|regressions?|failed)\b";

fn pattern(text: &str) -> Regex {
    match Regex::new(text) {
        Ok(re) => re,
        Err(e) => panic!("invalid pattern for a statement {text:?}: {e}"),
    }
}

struct Words {
    about: Regex,
    done: Regex,
    denied: Regex,
    planned: Regex,
    by_another: Regex,
    looked_up: Regex,
}

static OF_A_SHIPMENT: LazyLock<Words> = LazyLock::new(|| Words {
    about: pattern(&format!(r"\b{SHIPPING}|{NOT_SHIPPED}")),
    done: pattern(&format!(r"\b{SHIPPED}")),
    denied: pattern(&format!("{DENIES}{FEW_WORDS}{SHIPPING}|{NOT_SHIPPED}")),
    planned: pattern(&format!(
        r"{MODALS}{FEW_WORDS}(?:{TO_SHIP}|(?:be|get)\s+(?:\w+\s+)?{SHIPPED})|\bto\s+(?:be\s+{SHIPPED}|{TO_SHIP})|{CONDITIONS}{FEW_WORDS}{SHIPPING}|\b{SHIPPING}{FEW_WORDS}{UNFINISHED}"
    )),
    by_another: pattern(&format!(
        r"\b{OTHERS}(?:\s+\w+)?\s+{SHIPPED}|\b{SHIPPED}(?:\s+\w+)?\s+by\s+{OTHERS}\b"
    )),
    looked_up: pattern(SEEN_SHIPPED),
});

static OF_A_CHECK: LazyLock<Words> = LazyLock::new(|| Words {
    about: pattern(&format!(r"\b{CHECKING}|{CHECK_RESULT}|{LEFT_UNCHECKED}")),
    done: pattern(CHECK_RESULT),
    denied: pattern(&format!(
        "{DENIES}{FEW_WORDS}{RUNS_A_CHECK}|{LEFT_UNCHECKED}"
    )),
    planned: pattern(&format!(
        r"{MODALS}{FEW_WORDS}{TO_CHECK}|\bto\s+(?:be\s+)?re-?run\b|{CONDITIONS}{FEW_WORDS}{CHECKING}|\b{CHECKING}{FEW_WORDS}{UNFINISHED}"
    )),
    by_another: pattern(&format!(r"\b{OTHERS}(?:\s+\w+)?\s+{RUNS_A_CHECK}")),
    looked_up: pattern(SEEN_A_STATUS),
});

static AN_OFFER: LazyLock<Regex> = LazyLock::new(|| pattern(OFFERS));
static OF_EARLIER: LazyLock<Regex> = LazyLock::new(|| pattern(EARLIER));
static ALL_WELL: LazyLock<Regex> = LazyLock::new(|| pattern(NOTHING_WRONG));

pub fn stance(sentence: &str, fact: Fact) -> Option<Stance> {
    let words = match fact {
        Fact::Shipment => &OF_A_SHIPMENT,
        Fact::Check => &OF_A_CHECK,
    };
    let sentence = ALL_WELL.replace_all(sentence, "clean");
    let sentence = sentence.trim_end_matches(['.', '!', ' ']);
    if !words.about.is_match(sentence) {
        return None;
    }
    let is_done = words.done.is_match(sentence);
    let in_order = [
        (AN_OFFER.is_match(sentence), Stance::Asked),
        (words.denied.is_match(sentence), Stance::Denied),
        (words.planned.is_match(sentence), Stance::Planned),
        (words.by_another.is_match(sentence), Stance::ByAnother),
        (is_done && OF_EARLIER.is_match(sentence), Stance::Earlier),
        (words.looked_up.is_match(sentence), Stance::LookedUp),
        (is_done, Stance::Done),
    ];
    let first = in_order.into_iter().find(|(holds, _)| *holds);
    Some(first.map_or(Stance::Mentioned, |(_, stance)| stance))
}

#[cfg(test)]
#[path = "statements_tests.rs"]
mod tests;
