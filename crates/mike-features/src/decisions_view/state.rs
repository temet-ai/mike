use serde::Serialize;

use crate::llm::decisions::registry::Point;
use crate::llm::decisions::view::{FleetMode, Learning};

pub const QUIET_DAYS: i64 = 28;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Rule,
    Inactive,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Policy {
    pub mode: String,
    pub source: &'static str,
    pub in_force: bool,
    pub reason: Option<String>,
    pub exceptions: Vec<FleetMode>,
}

#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub ever_asked: bool,
    pub asked_lately: bool,
    pub by_rule: i64,
    pub asked: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    pub code: &'static str,
    pub text: String,
}

impl Why {
    fn new(code: &'static str, text: impl Into<String>) -> Self {
        Self {
            code,
            text: text.into(),
        }
    }
}

fn first_letter(text: &str, change: fn(char) -> String) -> String {
    let mut letters = text.trim().trim_end_matches('.').chars();
    letters.next().map_or_else(String::new, |first| {
        format!("{}{}.", change(first), letters.as_str())
    })
}

fn sentence(text: &str) -> String {
    first_letter(text, |c| c.to_uppercase().collect())
}

fn ending(text: &str) -> String {
    first_letter(text, |c| c.to_lowercase().collect())
}

fn plural(count: i64, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn unresolved(def: &Point, learning: &Learning) -> Why {
    if learning.examples > 0 {
        let text = format!(
            "{} from {} to learn from.",
            plural(learning.examples, "proven case", "proven cases"),
            plural(learning.groups, "session or task", "sessions or tasks"),
        );
        return Why::new("has_proven_cases", text);
    }
    let text = format!("No proven case yet. Needs: {}", ending(def.evidence));
    Why::new("no_proven_case", text)
}

pub fn of(def: &Point, policy: &Policy, seen: Seen, learning: &Learning) -> (State, Why) {
    if !policy.in_force {
        let why = policy.reason.as_deref().map(sentence);
        let text = why.unwrap_or_else(|| "Switched off.".to_owned());
        return (State::Inactive, Why::new("switched_off", text));
    }
    if seen.by_rule > seen.asked {
        let text = format!(
            "A rule in code settled {} of {} cases in the last {QUIET_DAYS} days. The model was asked about the rest.",
            seen.by_rule,
            seen.by_rule + seen.asked
        );
        return (State::Rule, Why::new("settled_by_rule", text));
    }
    if !seen.ever_asked {
        let text = "Never asked: no work has reached this point yet.";
        return (State::Inactive, Why::new("never_asked", text));
    }
    if !seen.asked_lately {
        let text = format!("Not asked in the last {QUIET_DAYS} days.");
        return (State::Inactive, Why::new("not_asked_lately", text));
    }
    (State::Unresolved, unresolved(def, learning))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::decisions::registry;

    const LIVE: Seen = Seen {
        ever_asked: true,
        asked_lately: true,
        by_rule: 0,
        asked: 40,
    };

    fn on() -> Policy {
        Policy {
            mode: "on".to_owned(),
            source: "setting",
            in_force: true,
            reason: None,
            exceptions: Vec::new(),
        }
    }

    fn state_of(policy: &Policy, seen: Seen, learning: &Learning) -> (State, String) {
        registry::get("mail_reply_link").map_or_else(
            || (State::Inactive, "not registered".to_owned()),
            |def| {
                let (state, why) = of(def, policy, seen, learning);
                (state, why.text)
            },
        )
    }

    #[test]
    fn a_point_without_proof_names_the_evidence_it_waits_for() {
        let (state, why) = state_of(&on(), LIVE, &Learning::default());
        assert_eq!(state, State::Unresolved);
        let evidence = registry::get("mail_reply_link").map_or("", |def| def.evidence);
        assert_eq!(
            why,
            format!("No proven case yet. Needs: {}", ending(evidence))
        );
        assert!(why.ends_with('.') && !why.ends_with(".."));
    }

    #[test]
    fn a_point_with_proof_says_how_much_of_it_there_is() {
        let learning = Learning {
            examples: 1,
            groups: 1,
            ..Learning::default()
        };
        let (state, why) = state_of(&on(), LIVE, &learning);
        assert_eq!(state, State::Unresolved);
        assert_eq!(why, "1 proven case from 1 session or task to learn from.");
    }

    #[test]
    fn a_switched_off_point_is_inactive_even_when_it_was_asked() {
        let off = Policy {
            in_force: false,
            reason: Some("The session judge is off, and only it asks this point".to_owned()),
            ..on()
        };
        let (state, why) = state_of(&off, LIVE, &Learning::default());
        assert_eq!(state, State::Inactive);
        assert_eq!(
            why,
            "The session judge is off, and only it asks this point."
        );
    }

    #[test]
    fn a_rule_and_silence_each_have_their_state() {
        let settled = Seen {
            by_rule: 90,
            ..LIVE
        };
        assert_eq!(
            state_of(&on(), settled, &Learning::default()).0,
            State::Rule
        );
        let never = Seen {
            ever_asked: false,
            asked_lately: false,
            asked: 0,
            ..LIVE
        };
        assert_eq!(
            state_of(&on(), never, &Learning::default()).0,
            State::Inactive
        );
        let quiet = Seen {
            asked_lately: false,
            ..LIVE
        };
        assert_eq!(
            state_of(&on(), quiet, &Learning::default()).1,
            "Not asked in the last 28 days."
        );
    }
}
