use super::assessment::{Counts, Decision, LessonEntry};
use super::evidence::Verdict;

const MIN_SESSIONS: i64 = 10;
const MAX_REWORDINGS: i64 = 2;
const REOPENS: [&str; 2] = ["came_back", "corrected_anyway"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Author {
    Person,
    NotRecorded,
    Generated,
}

impl Author {
    pub fn from_code(code: &str) -> Self {
        match code {
            "generated" => Self::Generated,
            "person" => Self::Person,
            _ => Self::NotRecorded,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub id: i64,
    pub text: String,
    pub counts: Option<Counts>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    pub id: i64,
    pub revision: i32,
    pub text: String,
    pub author: Author,
    pub worked_example: bool,
    pub active: bool,
    pub own: bool,
    pub counts: Counts,
    pub disputed: i64,
    pub rewordings: i64,
    pub in_rules_file: bool,
    pub reach: String,
    pub replaces: Option<Replaced>,
    pub last: Option<LessonEntry>,
}

impl Lesson {
    fn may_be_changed(&self) -> Result<(), &'static str> {
        if !self.active {
            return Err("it is no longer in use");
        }
        if !self.own {
            return Err("another project owns it");
        }
        match self.author {
            Author::Person => Err("the operator wrote it"),
            Author::NotRecorded => Err("nobody recorded who wrote it"),
            Author::Generated => Ok(()),
        }
    }

    fn may_get_a_new_text(&self) -> Result<(), &'static str> {
        self.may_be_changed()?;
        if self.worked_example {
            Err("it is a worked example, not a rule")
        } else {
            Ok(())
        }
    }

    fn misses_its_sessions(&self) -> Result<(), &'static str> {
        if self.disputed > 0 {
            Ok(())
        } else if self.counts.judged < MIN_SESSIONS {
            Err("fewer than 10 sessions were judged")
        } else if self.counts.used * 10 > self.counts.judged {
            Err("more than 10% of its sessions used it")
        } else {
            Ok(())
        }
    }

    pub fn may_be_reworded(&self) -> Result<(), &'static str> {
        self.may_get_a_new_text()?;
        self.misses_its_sessions()?;
        if self.in_rules_file {
            Err("every session reads it in the rules file")
        } else if self.rewordings >= MAX_REWORDINGS {
            Err("reviews reworded it twice in a row already")
        } else {
            Ok(())
        }
    }

    pub fn may_be_joined(&self) -> Result<(), &'static str> {
        self.may_get_a_new_text()?;
        if self.in_rules_file {
            Err("every session reads it in the rules file")
        } else {
            Ok(())
        }
    }

    pub fn may_join(&self, other: &Self) -> Result<(), String> {
        for lesson in [self, other] {
            lesson
                .may_be_joined()
                .map_err(|why| format!("L{}: {why}", lesson.id))?;
        }
        if self.reach == other.reach {
            Ok(())
        } else {
            Err("they are given to different sessions".to_owned())
        }
    }

    pub fn may_leave_rules_file(&self) -> Result<(), &'static str> {
        if self.in_rules_file {
            self.may_be_changed()?;
            self.misses_its_sessions()
        } else {
            Err("it is no longer in the rules file")
        }
    }

    pub fn may_be_withdrawn(&self) -> Result<(), &'static str> {
        self.may_be_changed()?;
        if self.disputed == 0 {
            Err("no session followed this text and was then corrected on it")
        } else {
            Ok(())
        }
    }

    pub fn may_be_withdrawn_with(&self, disputed: &Self) -> Result<(), &'static str> {
        self.may_be_changed()?;
        if self.text.trim() != disputed.text.trim() {
            Err("its wording differs and needs its own evidence")
        } else if self.reach == disputed.reach {
            Ok(())
        } else {
            Err("it is given to different sessions")
        }
    }

    pub fn allowed(&self) -> String {
        let text = self.new_text_allowed();
        if self.may_be_withdrawn().is_ok() {
            format!("{text}; may be withdrawn")
        } else {
            text
        }
    }

    fn new_text_allowed(&self) -> String {
        if self.in_rules_file {
            let read = "every session reads it in the rules file";
            return self.may_leave_rules_file().map_or_else(
                |why| format!("{read}, and it may not be taken out: {why}"),
                |()| format!("{read}; reword takes it out"),
            );
        }
        self.may_be_reworded().map_or_else(
            |why| format!("may not be reworded: {why}"),
            |()| "may be reworded".to_owned(),
        )
    }

    pub fn settled(&self, verdicts: &[&Verdict]) -> bool {
        if !self.active {
            return true;
        }
        let Some(last) = self
            .last
            .as_ref()
            .filter(|last| last.decision == Decision::Keep)
        else {
            return false;
        };
        last.revision == self.revision
            && (last.counts.judged..2 * last.counts.judged.max(1)).contains(&self.counts.judged)
            && !verdicts
                .iter()
                .any(|v| v.of_current_text && REOPENS.contains(&v.label.as_str()))
    }
}

#[cfg(test)]
#[path = "lesson_tests.rs"]
mod tests;
