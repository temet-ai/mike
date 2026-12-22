use serde_json::Value;

use crate::parts::{Part, PartSettings, SettingReader};
use crate::settings::SettingApplies;

use super::compare;

pub const PROMPT: &str = include_str!("prompt.md");

pub fn part<S>() -> Part<S> {
    Part {
        settings: FinishCheckLessons::declared(),
        ..Part::named("finish_check_lessons")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FinishCheckLessons {
    pub max_per_day: i64,
    pub prompt: String,
    pub compare_prompt: String,
}

impl PartSettings for FinishCheckLessons {
    const GROUP: &'static str = "Lessons from what sessions left out";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            max_per_day: from.int(
                "finish_check_lessons.max_per_day",
                100,
                0..=1000,
                "Calls for finds per day",
                "How many model calls a UTC day the lesson proposer may spend on finds: what a session found it had left out when it was held before it stopped. Reading a find takes one call, and comparing it with the nearest finds and lessons takes a second. They are not taken from the proposer's calls for corrections. 0 reads none. It works only while the judge_lessons toggle is on.",
            ),
            prompt: from.text(
                "finish_check_lessons.prompt",
                PROMPT,
                16_384,
                "Find prompt",
                "The instructions that turn one find into the rule that is compared with other sessions' finds and with the lessons that exist. The answer schema is fixed, so the prompt must keep asking for its fields. Read at the start of every proposer pass; a blank prompt falls back to the built-in text.",
            ),
            compare_prompt: from.text(
                "finish_check_lessons.compare_prompt",
                compare::PROMPT,
                16_384,
                "Same kind of step prompt",
                "The instructions that decide which finds of other sessions, and which lessons that exist, are about the same kind of step as a new find, and that write the one rule covering them. The answer schema is fixed, so the prompt must keep asking for its fields. Read at the start of every proposer pass; a blank prompt falls back to the built-in text.",
            ),
        }
    }
}

impl FinishCheckLessons {
    pub fn from_rows(rows: &[(String, Value)]) -> Self {
        Self::of_rows(&rows.iter().cloned().collect())
    }
}
