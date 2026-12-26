use serde_json::{Value, json};

use crate::lesson_cache::assignment::SentBy;
use crate::lesson_cache::{Choice, ChosenBy};

#[derive(Debug, Clone, PartialEq)]
pub struct SuppliedLesson {
    pub lesson_id: i64,
    pub route: &'static str,
    pub score: Option<f64>,
    pub choice: Option<Choice>,
    pub supplies: Option<i32>,
    pub sent_by: SentBy,
    pub as_sent: Option<AsSent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsSent {
    pub text: String,
    pub revision: Option<i32>,
    pub at_step: bool,
}

impl SuppliedLesson {
    fn at_step(&self) -> bool {
        self.as_sent.as_ref().is_some_and(|sent| sent.at_step)
    }

    fn was_chosen_for_its_place(&self) -> bool {
        self.choice
            .is_some_and(|choice| (choice.rule == ChosenBy::Step) == self.at_step())
    }
}

impl SuppliedLesson {
    fn row(&self) -> Value {
        let sent = self.as_sent.as_ref();
        json!({
            "text": sent.map(|sent| &sent.text),
            "revision": sent.and_then(|sent| sent.revision),
            "chosen_revision": self.choice.and_then(|choice| choice.revision),
            "at_step": sent.map(|sent| sent.at_step),
            "chosen_for_it": self.was_chosen_for_its_place(),
        })
    }
}

pub(super) fn rows(lessons: &[SuppliedLesson]) -> Value {
    lessons.iter().map(SuppliedLesson::row).collect()
}

#[cfg(test)]
#[path = "as_sent_tests.rs"]
mod tests;
