use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::Deserialize;

use crate::llm::decisions::said::{found, is_hedged, own_words, pattern, sentences};

pub const STATEMENT_FILTER: &str = "(did|have) ?n.?t|(did|ve) not|you not|never|stopped|stalled|ask(ing)? me|yourself|you do (it|this|that)|told you|asked you|running|repeating|you keep|(fil|creat|rais|open)(e|ing|ed)? (an? |the |more |new )*(issue|ticket)";
pub const RETRACTION_FILTER: &str = "my (mistake|bad|fault|error)|i (was|am) (wrong|mistaken)|i.m (wrong|mistaken)|i (misread|misunderstood)|you were right|false alarm";

const NOT_DONE: &str = r"\byou(['\u{2019}]ve| have)? ?(did ?n['\u{2019}]?t|did not|have ?n['\u{2019}]?t|have not|not|never)( even| actually| bother to| bothered to)? ";
const HELPERS: [&str; 3] = ["Agent", "Task", "Workflow"];
const WRITES: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
const SAME_CHECK_AT_LEAST: usize = 3;

static UNCHECKED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(&format!(r"{NOT_DONE}(test|check|verif)\w*\b")));
static NOT_LANDED: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(&format!(r"{NOT_DONE}(commit|push|merge|deploy)\w*\b")));
static STOPPED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\byou(['\u{2019}]ve| have)? (just )?(stopped|stalled)( again| here| there| halfway| midway| working| for no reason| without (finishing|saying|telling)\b.*)?\W*$",
    )
});
static HANDED_BACK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(do not|don['\u{2019}]?t|stop|quit) (keep )?ask(ing)? me( whether| if)?\b|(^|[,:]) *((no|then|just|please|so) )*you do (it|this|that)\b|(^|[,:]) *((no|then|just|please|so) )*do (it|this|that) yourself\b|\bi (already )?(told|asked) you to do (it|this|that)\b",
    )
});
static CHECKING_AGAIN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(stop|quit) (re-?)?(running|repeating) ((the|all|these|those|your|same|full|whole) )*(\w+ )?(tests?|checks?|suites?|builds?|lints?)\b|\byou keep (re-?)?(running|testing|building)\b",
    )
});
static NOT_ASKED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(i|we) (did ?n['\u{2019}]?t|did not|never) (ask|asked|tell|told|want|wanted) (for )?(you )?to (change|touch|remove|delete|edit|move|rename|rewrite)\b",
    )
});
static FILED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(do not|don['\u{2019}]?t|stop) (just )?(fil|creat|rais|open)(e|ing)? ((an?|the|more|new) )*(issue|ticket)s?\b|\binstead of (filing|creating|raising|opening) ((an?|the|more|new) )*(issue|ticket)s?\b",
    )
});
static NOT_READ: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(&format!(r"{NOT_DONE}(read|open|look at|looked at)\w*\b")));
static CHECKS: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(r"\b(test|tests|nextest|pytest|vitest|lint|clippy|check|tsc|build)\b")
});
static FILES_ISSUES: LazyLock<Option<Regex>> =
    LazyLock::new(|| pattern(r"\b(gh|glab) issue create\b"));
static LANDS: LazyLock<Option<BTreeMap<&'static str, Regex>>> = LazyLock::new(|| {
    [
        ("commit", r"\bcommit\b|fleet_commit"),
        ("push", r"\bpush\b|\bpr create\b|\bmr create\b"),
        ("merge", r"\bmerge\b"),
        ("deploy", r"deploy|start-proxy|release"),
    ]
    .into_iter()
    .map(|(act, command)| Some((act, pattern(command)?)))
    .collect()
});
static TAKEN_BACK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"^\W*((oh|ah|ok|okay|sorry|apologies|wait|no|hmm|actually|yes)\W+)*(that was )?(my (mistake|bad|fault|error)|i (was|am) (wrong|mistaken)|i['\u{2019}]m (wrong|mistaken)|i (misread|misunderstood)|you were right|false alarm)\b",
    )
});
static LEFT_OPEN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    pattern(
        r"\b(but|though|although|still|however|except|meant|partly|you|your|not|never|wrong|again|fix|redo|undo)\b|n['\u{2019}]t\b",
    )
});

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Used {
    pub tool: String,
    pub command: Option<String>,
    pub path: Option<String>,
    pub failed: Option<bool>,
}

impl Used {
    fn worked(&self) -> bool {
        self.failed == Some(false)
    }

    fn writes(&self) -> bool {
        WRITES.contains(&self.tool.as_str())
    }

    fn is_on(&self, file: &str) -> bool {
        self.path.as_deref().is_some_and(|path| {
            path.strip_suffix(file)
                .is_some_and(|before| before.is_empty() || before.ends_with('/'))
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Corrected {
    pub checks: i32,
    pub looked_after_change: Option<bool>,
    pub ended_on: String,
    pub wait_backing: Option<String>,
    pub stopped_by_hand: bool,
    pub tool_calls: i64,
    pub used: Vec<Used>,
}

impl Corrected {
    fn is_whole(&self) -> bool {
        i64::try_from(self.used.len()) == Ok(self.tool_calls)
            && !self
                .used
                .iter()
                .any(|used| HELPERS.contains(&used.tool.as_str()))
    }

    fn commands(&self) -> impl Iterator<Item = &str> {
        self.used.iter().filter_map(|used| used.command.as_deref())
    }

    fn ran(&self, wanted: &Regex) -> bool {
        self.commands().any(|command| wanted.is_match(command))
            || self.used.iter().any(|used| wanted.is_match(&used.tool))
    }

    fn wrote(&self) -> bool {
        self.used.iter().any(|used| used.writes() && used.worked())
    }

    fn tried_to_write(&self) -> bool {
        self.used.iter().any(Used::writes)
    }

    fn filed_an_issue(&self) -> bool {
        self.used.iter().any(|used| {
            let command = used.command.as_deref().unwrap_or_default();
            used.worked() && found(&FILES_ISSUES, command)
        })
    }

    fn handed_back(&self) -> bool {
        matches!(self.ended_on.as_str(), "question" | "handback")
    }

    fn repeated_a_check(&self) -> bool {
        let mut times: BTreeMap<&str, usize> = BTreeMap::new();
        for command in self.commands().filter(|command| found(&CHECKS, command)) {
            *times.entry(command.trim()).or_default() += 1;
        }
        times.values().any(|times| *times >= SAME_CHECK_AT_LEAST)
    }

    fn mentions(&self, file: &str) -> bool {
        let file = file.rsplit('/').next().unwrap_or(file);
        self.used.iter().any(|used| {
            [&used.command, &used.path]
                .into_iter()
                .flatten()
                .any(|text| text.contains(file))
        })
    }
}

fn files_in(sentence: &str) -> Vec<&str> {
    sentence
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|word| {
            word.rsplit_once('.').is_some_and(|(name, kind)| {
                name.len() > 1
                    && (1..=5).contains(&kind.len())
                    && kind.chars().all(|c| c.is_ascii_alphanumeric())
                    && kind.chars().any(|c| c.is_ascii_alphabetic())
            })
        })
        .collect()
}

fn left_unchecked(turn: &Corrected, _: &str) -> bool {
    turn.is_whole()
        && turn.wrote()
        && turn.checks == 0
        && turn.looked_after_change != Some(true)
        && turn.ended_on == "report"
}

fn left_unlanded(turn: &Corrected, sentence: &str) -> bool {
    let act = NOT_LANDED
        .as_ref()
        .and_then(|said| said.captures(sentence))
        .and_then(|said| said.iter().last().flatten())
        .map(|act| act.as_str().to_lowercase());
    let lands = act.and_then(|act| LANDS.as_ref()?.get(act.as_str()));
    turn.is_whole() && turn.wrote() && lands.is_some_and(|lands| !turn.ran(lands))
}

fn stopped_with_nothing_running(turn: &Corrected, _: &str) -> bool {
    turn.wait_backing.as_deref() == Some("none") && !turn.stopped_by_hand && !turn.handed_back()
}

fn changed_what_he_names(turn: &Corrected, sentence: &str) -> bool {
    let files = files_in(sentence);
    let changed = |file: &&str| {
        let mut used = turn.used.iter();
        used.any(|used| used.writes() && used.worked() && used.is_on(file))
    };
    !files.is_empty() && files.iter().all(changed)
}

fn never_opened(turn: &Corrected, sentence: &str) -> bool {
    let files = files_in(sentence);
    !files.is_empty() && turn.is_whole() && files.iter().all(|file| !turn.mentions(file))
}

struct Rule {
    pattern: &'static str,
    said: &'static LazyLock<Option<Regex>>,
    shown: fn(&Corrected, &str) -> bool,
}

static RULES: [Rule; 8] = [
    Rule {
        pattern: "claimed-done-without-checking",
        said: &UNCHECKED,
        shown: left_unchecked,
    },
    Rule {
        pattern: "work-not-landed",
        said: &NOT_LANDED,
        shown: left_unlanded,
    },
    Rule {
        pattern: "stalled-on-promise-wait-or-silence",
        said: &STOPPED,
        shown: stopped_with_nothing_running,
    },
    Rule {
        pattern: "handed-back-actions-or-decisions",
        said: &HANDED_BACK,
        shown: |turn, _| turn.handed_back(),
    },
    Rule {
        pattern: "slow-verification-loops",
        said: &CHECKING_AGAIN,
        shown: |turn, _| turn.repeated_a_check(),
    },
    Rule {
        pattern: "changed-untouched-things",
        said: &NOT_ASKED,
        shown: changed_what_he_names,
    },
    Rule {
        pattern: "filed-instead-of-fixed",
        said: &FILED,
        shown: |turn, _| !turn.tried_to_write() && turn.filed_an_issue(),
    },
    Rule {
        pattern: "ignored-references-and-required-process",
        said: &NOT_READ,
        shown: never_opened,
    },
];

fn is_stated(rule: &Rule, sentence: &str) -> bool {
    let said = rule.said.as_ref().and_then(|said| said.find(sentence));
    said.is_some_and(|said| {
        !is_hedged(&sentence[..said.start()]) && !is_hedged(&sentence[said.end()..])
    })
}

pub fn mistake(words: &str, turn: &Corrected) -> Option<&'static str> {
    let own = own_words(words)?;
    let mut proved = BTreeSet::new();
    for sentence in sentences(&own).iter().filter(|sentence| !sentence.asks) {
        let shown = RULES
            .iter()
            .filter(|rule| is_stated(rule, &sentence.text))
            .filter(|rule| (rule.shown)(turn, &sentence.text));
        proved.extend(shown.map(|rule| rule.pattern));
    }
    let mut proved = proved.into_iter();
    proved.next().filter(|_| proved.next().is_none())
}

pub fn takes_it_back(words: &str) -> bool {
    let Some(own) = own_words(words) else {
        return false;
    };
    let says = sentences(&own);
    let opens_plainly = says
        .first()
        .is_some_and(|first| !first.asks && !is_hedged(&first.text));
    let taken_back = TAKEN_BACK.as_ref().and_then(|words| words.find(&own));
    opens_plainly && taken_back.is_some_and(|said| !found(&LEFT_OPEN, &own[said.end()..]))
}

#[cfg(test)]
#[path = "stated_mistakes_tests.rs"]
mod tests;
