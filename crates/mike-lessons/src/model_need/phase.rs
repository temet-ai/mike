use std::sync::LazyLock;

use regex::Regex;

use crate::wire::genuine::PromptKind;
use crate::wire::genuine::templates::match_template;
use crate::wire::system_reminder::{CLOSE_PREFIX, OPEN_PREFIX, without_closed_blocks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activity {
    Refinement,
    PlanReview,
    ChangeReview,
    Implementation,
}

struct Role {
    activity: Activity,
    assigned: Regex,
    requested: Regex,
    performer: Regex,
}

struct Scope {
    activity: Activity,
    cue: Regex,
    subject: Regex,
}

const LABEL: &str = r"(?i)^(?:[\w-]+:\s+)?";
const REFERENCE: &str = r"(?:[\w./-]*[#!](?:[A-Za-z]+-)?\d+|https?://\S+/\d+)";
const ENDS: &str = r"[ \t]*(?:[:.\n]|$)";
const PLACE: &str = r"(?i)^\s*(?:(?:in|for|on)\s+(?:[^,;:.\n]|\.\S){1,60},\s+)?";
const ONE: &str = r"(?:(?:an?|the|any|each|every)\s+)?(?:[\w-]+\s+)?";
const CLAUSE: &str = r"(?:\s+(?:for|in|of|from|on|with|at|by|against)\s+[^,;:.\n]{1,60})?,";
const TICKET: &str = r"(?:tickets?|issues?|story|stories)";
const CHANGE: &str = r"(?:pull\s+requests?|merge\s+requests?|PRs?|MRs?)";

static ROLES: LazyLock<[Role; 4]> = LazyLock::new(|| {
    [
        Role {
            activity: Activity::Refinement,
            assigned: pattern(&format!(
                r"{LABEL}refine\s+(?:(?:(?:the|this)\s+)?(?:{TICKET}\s+)?(?:(?:for|of)\s+)?{REFERENCE}|(?:the|this)\s+{TICKET}){ENDS}"
            )),
            requested: pattern(&format!(
                r"(?i)\brefin(?:e|es|ing|ement)\b|\bbe\s+refined\b|\bgroom(?:ing)?\b|\btriag(?:e|ing)\b|\b(?:write|rewrite|draft|record|revise|edit|clarify|split|submit|send|propose)\s+(?:(?:the|this|a|its|your)\s+)?(?:\w+\s+)?(?:{TICKET}|plans?)\b"
            )),
            performer: pattern(r"(?i)\brefiners?\b"),
        },
        Role {
            activity: Activity::PlanReview,
            assigned: pattern(&format!(
                r"{LABEL}review\s+the\s+plan\s+(?:for|of)\s+{REFERENCE}\b"
            )),
            requested: pattern(
                r"(?i)\breview(?:s|ing)?\s+(?:(?:[\w']+\s+){0,3}plans?|it|them|everything)\b|\bplans?[\s-]+review\b|\b(?:judge|check)\s+the\s+plan\b",
            ),
            performer: pattern(r"(?i)\breviewers?\b"),
        },
        Role {
            activity: Activity::ChangeReview,
            assigned: pattern(&format!(
                r"{LABEL}review\s+(?:the\s+)?{CHANGE}\s+(?:(?:for|of)\s+)?{REFERENCE}\b"
            )),
            requested: pattern(&format!(
                r"(?i)\breview(?:s|ing)?\s+(?:(?:[\w']+\s+){{0,3}}(?:{CHANGE}|diffs?|changes?|commits?|code|branch)|it|them|everything)\b|\b(?:{CHANGE}|code)[\s-]+review\b"
            )),
            performer: pattern(r"(?i)\breviewers?\b"),
        },
        Role {
            activity: Activity::Implementation,
            assigned: pattern(&format!(
                r"{LABEL}(?:work\s+on|implement)\s+{REFERENCE}{ENDS}"
            )),
            requested: pattern(
                r"(?i)\bimplement(?:s|ed|ing|ation)?\b|\bwork(?:ing)?\s+on\b|\bfix(?:es|ing)?\b|\bbuild(?:s|ing)?\b",
            ),
            performer: pattern(r"(?i)\b(?:implementer|author|builder)s?\b"),
        },
    ]
});

static SCOPES: LazyLock<[Scope; 3]> = LazyLock::new(|| {
    [
        Scope {
            activity: Activity::Refinement,
            cue: pattern(&format!(
                r"{PLACE}(?:(?:when|whenever|while)\s+refining\s+{ONE}{TICKET}{CLAUSE}|(?:during|in|for)\s+(?:ticket|issue|backlog)\s+refinement,|(?:ticket|issue|backlog)\s+refinement\s+is\s+(?:done|handled|run|carried\s+out|performed)\s+(?:\w+\s+)?by\b)"
            )),
            subject: pattern(&format!(
                r"(?i)\b(?:refin(?:e|es|ing|ement)|{TICKET}|plans?)\b"
            )),
        },
        Scope {
            activity: Activity::PlanReview,
            cue: pattern(&format!(
                r"{PLACE}(?:when|whenever|while)\s+reviewing\s+{ONE}plans?{CLAUSE}"
            )),
            subject: pattern(r"(?i)\b(?:review(?:s|ing)?|plans?)\b"),
        },
        Scope {
            activity: Activity::ChangeReview,
            cue: pattern(&format!(
                r"{PLACE}(?:when|whenever|while)\s+reviewing\s+{ONE}{CHANGE}{CLAUSE}"
            )),
            subject: pattern(&format!(r"(?i)\b(?:review(?:s|ing)?|{CHANGE}|diffs?)\b")),
        },
    ]
});

static ALTERNATIVE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)\b(?:and|or)\b"));

static LIST_GOES_ON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?i)^\s*(?:(?:an?|the|its|any|or|and)\s+)*(?:(?:{CHANGE}|{TICKET}|plans?|diffs?|commits?|code)\s*(?:,|(?:or|and)\b)|\w+ing\b)"
    ))
});

static WIDER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:[.;!?]\s+|\n\s*(?:[-*]\s+)?)(?:(?:also|and),?\s+)?(?:when|whenever|while|during|in|for|outside)\b|\b(?:everywhere|elsewhere|otherwise|generally|regardless|in\s+general|by\s+the\s+time)\b|\b(?:any|all|every|each|other)\s+(?:[\w-]+\s+)?(?:session|stage|task|work|agent|role)s?\b",
    )
});

static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| pattern(r"[.!?]\s+|\n\s*"));

static WRAPPER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^<([A-Za-z][\w:-]*)(?:\s[^<>]*)?>"));

fn pattern(source: &str) -> Regex {
    Regex::new(source).unwrap_or_else(|error| unreachable!("fixed pattern: {error}"))
}

pub(super) fn misplaced(lesson: &str, prompt: &str) -> bool {
    let Some(scoped) = scope(lesson) else {
        return false;
    };
    let text = without_closed_blocks(prompt);
    let Some(assigned) = assigned(&text) else {
        return false;
    };
    separate(scoped, assigned.activity)
        && !requested(scoped, &text)
        && !assigned.requested.is_match(lesson)
        && !assigned.performer.is_match(lesson)
}

pub(super) fn owner(lesson: &str) -> Option<&'static str> {
    match scope(lesson)? {
        Activity::Refinement => Some("refiner"),
        Activity::PlanReview | Activity::ChangeReview => Some("reviewer"),
        Activity::Implementation => None,
    }
}

fn separate(scoped: Activity, assigned: Activity) -> bool {
    use Activity::{ChangeReview, Implementation, PlanReview, Refinement};
    matches!(
        (scoped, assigned),
        (Refinement, PlanReview | ChangeReview | Implementation)
            | (ChangeReview, Refinement | PlanReview)
            | (PlanReview, ChangeReview | Implementation)
    )
}

fn requested(activity: Activity, text: &str) -> bool {
    ROLES
        .iter()
        .any(|role| role.activity == activity && role.requested.is_match(text))
}

fn scope(lesson: &str) -> Option<Activity> {
    let (scope, cue) = SCOPES
        .iter()
        .find_map(|scope| scope.cue.find(lesson).map(|cue| (scope, cue)))?;
    let rest = &lesson[cue.end()..];
    let narrow = !ALTERNATIVE.is_match(cue.as_str())
        && !LIST_GOES_ON.is_match(rest)
        && !WIDER.is_match(rest)
        && SENTENCE_END
            .split(rest)
            .skip(1)
            .filter(|sentence| !sentence.trim().is_empty())
            .all(|sentence| scope.subject.is_match(sentence));
    narrow.then_some(scope.activity)
}

fn assigned(text: &str) -> Option<&'static Role> {
    let unclear = text.contains(OPEN_PREFIX)
        || text.contains(CLOSE_PREFIX)
        || match_template(text).is_some_and(|kind| kind != PromptKind::LauncherPrompt);
    if unclear {
        return None;
    }
    let opening = opening(text);
    ROLES.iter().find(|role| role.assigned.is_match(opening))
}

fn opening(text: &str) -> &str {
    let mut rest = text.trim();
    while let Some(tag) = WRAPPER.captures(rest) {
        let inside = &rest[tag[0].len()..];
        let closing = format!("</{}", &tag[1]);
        rest = match inside.split_once(closing.as_str()) {
            Some((within, end)) => match end.split_once('>') {
                Some((_, after)) if !after.trim().is_empty() => after,
                _ => within,
            },
            None => inside,
        }
        .trim();
    }
    rest
}

#[cfg(test)]
#[path = "phase_tests.rs"]
mod tests;
