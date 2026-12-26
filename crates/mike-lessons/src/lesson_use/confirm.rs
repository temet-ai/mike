use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::equal_text::{EqualText, at_equal_text};
use super::examples::Example;
use super::standing::{Standing, StandingCheck, not_seen_by};

const MOST_DAYS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Confirmation {
    pub candidate: i64,
    pub made_from_cases_until: DateTime<Utc>,
    pub new_cases: EqualText,
    pub harm: StandingCheck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Waits(String),
    Fails(String),
    Holds,
}

pub fn confirm(candidate: &Standing, examples: &[Example]) -> Confirmation {
    let new = not_seen_by(&candidate.fit, examples, examples);
    Confirmation {
        candidate: candidate.fit.fit_id,
        made_from_cases_until: candidate.fit.learnt_until,
        new_cases: at_equal_text(&candidate.fit.model, &new),
        harm: StandingCheck::of(candidate, examples, examples),
    }
}

impl Confirmation {
    fn progress(&self) -> String {
        let (seen, wanted) = (
            self.new_cases.used_families,
            self.new_cases.used_families_wanted,
        );
        format!("{seen} of {wanted} new session families with a used lesson since it was made")
    }

    fn on_new_sessions(&self) -> Verdict {
        if self.new_cases.used_families < self.new_cases.used_families_wanted {
            return Verdict::Waits(self.progress());
        }
        let why_not = self.new_cases.why_not_proven();
        why_not.map_or(Verdict::Holds, |why| {
            Verdict::Fails(format!("on sessions after it was made: {why}"))
        })
    }

    pub fn verdict(&self, timing: Verdict, now: DateTime<Utc>) -> Verdict {
        if let Some(fault) = self.harm.fault() {
            return Verdict::Fails(fault);
        }
        let found = match timing {
            Verdict::Holds => self.on_new_sessions(),
            Verdict::Waits(why) => Verdict::Waits(format!("{why}; {}", self.progress())),
            Verdict::Fails(why) => Verdict::Fails(why),
        };
        let is_over = now - self.made_from_cases_until > Duration::days(MOST_DAYS);
        match found {
            Verdict::Waits(why) if is_over => {
                Verdict::Fails(format!("not proven within {MOST_DAYS} days: {why}"))
            }
            found => found,
        }
    }
}

#[cfg(test)]
#[path = "confirm_tests.rs"]
mod tests;
