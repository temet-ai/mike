use serde::Serialize;

use super::learned::Standing;
use crate::llm::decisions::registry::Point;
use crate::llm::decisions::view::{FleetMode, Learning};

pub const QUIET_DAYS: i64 = 28;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Learned,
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
    let last = (
        learning.last_fit_decision.as_deref(),
        learning.last_fit_reason.as_deref(),
    );
    match last {
        (Some("insufficient"), Some(reason)) => {
            let text = format!("Too few cases for a fit yet. {}", sentence(reason));
            Why::new("too_few_cases", text)
        }
        (Some("candidate"), Some(reason)) => {
            let text = format!("A fitted model is on trial. {}", sentence(reason));
            Why::new("on_trial", text)
        }
        (Some("activated"), _) if learning.unusable.is_some() => {
            let why = learning.unusable.as_deref().map(sentence);
            let text = format!(
                "Its fitted model can't be used. {}",
                why.unwrap_or_default()
            );
            Why::new("model_unusable", text.trim_end())
        }
        (Some("activated"), _) => {
            let why = learning.taken_out_why.as_deref().map(sentence);
            let text = format!(
                "Its fitted model was taken out of use. {}",
                why.unwrap_or_default()
            );
            Why::new("taken_out_of_use", text.trim_end())
        }
        (Some(_), Some(reason)) => {
            let text = format!(
                "The last fitted model was not put in use. {}",
                sentence(reason)
            );
            Why::new("last_fit_not_used", text)
        }
        _ if learning.examples > 0 => {
            let text = format!(
                "{} from {}, and no fit has run on them yet.",
                plural(learning.examples, "example", "examples"),
                plural(learning.groups, "session or task", "sessions or tasks"),
            );
            Why::new("no_fit_yet", text)
        }
        _ => {
            let text = format!("No proven case yet. Needs: {}", ending(def.evidence));
            Why::new("no_proven_case", text)
        }
    }
}

fn chosen_but_not_answering(standing: &Standing, switched_on: bool) -> Why {
    let chosen = format!(
        "A fitted model is chosen for {} of its questions",
        standing.selected
    );
    if !switched_on {
        let text = format!("{chosen}, and fitted models are switched off.");
        return Why::new("fitted_models_off", text);
    }
    match standing.loaded_on {
        Some(0) => Why::new(
            "chosen_not_loaded",
            format!("{chosen}, and no machine has loaded it yet."),
        ),
        _ => Why::new(
            "chosen_not_answered",
            format!("{chosen}, and it has not answered yet."),
        ),
    }
}

pub fn of(
    def: &Point,
    policy: &Policy,
    seen: Seen,
    learning: &Learning,
    (standing, switched_on): (&Standing, bool),
) -> (State, Why) {
    if !policy.in_force {
        let why = policy.reason.as_deref().map(sentence);
        let text = why.unwrap_or_else(|| "Switched off.".to_owned());
        return (State::Inactive, Why::new("switched_off", text));
    }
    if standing.active > 0 {
        let reason = standing.reason.as_deref().map(sentence);
        let text = format!(
            "A fitted model answers {} of its questions. {}",
            standing.active,
            reason.unwrap_or_default()
        );
        return (
            State::Learned,
            Why::new("fitted_model_answers", text.trim_end()),
        );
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
    let why = if standing.selected > 0 {
        chosen_but_not_answering(standing, switched_on)
    } else {
        unresolved(def, learning)
    };
    (State::Unresolved, why)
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
        with(policy, seen, learning, (&Standing::default(), true))
    }

    fn with(
        policy: &Policy,
        seen: Seen,
        learning: &Learning,
        standing: (&Standing, bool),
    ) -> (State, String) {
        registry::get("mail_reply_link").map_or_else(
            || (State::Inactive, "not registered".to_owned()),
            |def| {
                let (state, why) = of(def, policy, seen, learning, standing);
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
    fn a_rejected_fit_and_a_thin_one_say_why() {
        let fit = |decision: &str| Learning {
            examples: 12,
            last_fit_decision: Some(decision.to_owned()),
            last_fit_reason: Some("it was right on 41 of 60 and today's answer on 44".to_owned()),
            ..Learning::default()
        };
        let (state, why) = state_of(&on(), LIVE, &fit("kept"));
        assert_eq!(state, State::Unresolved);
        assert!(why.starts_with("The last fitted model was not put in use. It was right on 41"));
        let (_, tried) = state_of(&on(), LIVE, &fit("candidate"));
        assert!(tried.starts_with("A fitted model is on trial. It was right on 41"));
        let (_, thin) = state_of(&on(), LIVE, &fit("insufficient"));
        assert!(thin.starts_with("Too few cases for a fit yet."));
    }

    #[test]
    fn examples_alone_do_not_make_a_point_learned() {
        let learning = Learning {
            examples: 1,
            groups: 1,
            ..Learning::default()
        };
        let (state, why) = state_of(&on(), LIVE, &learning);
        assert_eq!(state, State::Unresolved);
        assert_eq!(
            why,
            "1 example from 1 session or task, and no fit has run on them yet."
        );
    }

    #[test]
    fn a_switched_off_point_is_inactive_even_with_a_model_in_force() {
        let off = Policy {
            in_force: false,
            reason: Some("The session judge is off, and only it asks this point".to_owned()),
            ..on()
        };
        let answering = Standing {
            selected: 2,
            active: 2,
            ..Standing::default()
        };
        let (state, why) = with(&off, LIVE, &Learning::default(), (&answering, true));
        assert_eq!(state, State::Inactive);
        assert_eq!(
            why,
            "The session judge is off, and only it asks this point."
        );
    }

    #[test]
    fn a_fitted_model_a_rule_and_silence_each_have_their_state() {
        let learned = Standing {
            selected: 2,
            active: 2,
            reason: Some("right on 58 of 60 newer cases, before 49".to_owned()),
            ..Standing::default()
        };
        let (state, why) = with(&on(), LIVE, &Learning::default(), (&learned, true));
        assert_eq!(state, State::Learned);
        assert_eq!(
            why,
            "A fitted model answers 2 of its questions. Right on 58 of 60 newer cases, before 49."
        );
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

    #[test]
    fn a_model_that_was_used_and_taken_out_is_not_said_to_have_stayed_out() {
        let learning = Learning {
            last_fit_decision: Some("activated".to_owned()),
            last_fit_reason: Some("right on 44 of 50 newer cases".to_owned()),
            taken_out_why: Some("right on 21 of 34 cases since, before 29".to_owned()),
            ..Learning::default()
        };
        let (state, why) = state_of(&on(), LIVE, &learning);
        assert_eq!(state, State::Unresolved);
        assert_eq!(
            why,
            "Its fitted model was taken out of use. Right on 21 of 34 cases since, before 29."
        );
    }

    #[test]
    fn a_damaged_model_is_not_said_to_have_been_taken_out() {
        let learning = Learning {
            last_fit_decision: Some("activated".to_owned()),
            unusable: Some("it was changed after it was stored".to_owned()),
            ..Learning::default()
        };
        let (state, why) = state_of(&on(), LIVE, &learning);
        assert_eq!(state, State::Unresolved);
        assert_eq!(
            why,
            "Its fitted model can't be used. It was changed after it was stored."
        );
    }

    #[test]
    fn a_chosen_model_that_does_not_answer_is_not_called_learned() {
        let chosen = |loaded_on| Standing {
            selected: 1,
            loaded_on,
            ..Standing::default()
        };
        let say = |standing: Standing, switched_on| {
            with(&on(), LIVE, &Learning::default(), (&standing, switched_on))
        };
        let (state, why) = say(chosen(Some(0)), true);
        assert_eq!(state, State::Unresolved);
        assert!(why.ends_with("no machine has loaded it yet."), "{why}");
        let (_, waiting) = say(chosen(Some(2)), true);
        assert!(waiting.ends_with("it has not answered yet."), "{waiting}");
        let (_, off) = say(chosen(None), false);
        assert!(off.ends_with("fitted models are switched off."), "{off}");
    }
}
