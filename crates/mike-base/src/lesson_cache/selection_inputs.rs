use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UseRecord {
    pub judged: i64,
    pub applicable: i64,
    pub told: i64,
    pub used: i64,
}

impl UseRecord {
    pub(super) fn match_weight(self) -> f64 {
        let share = |hits: i64, of: i64| (hits as f64 + 1.0) / (of as f64 + 2.0);
        let was_ignored = self.told > self.used;
        let followed = if was_ignored {
            share(self.used, self.told)
        } else {
            1.0
        };
        2.0 * share(self.applicable, self.judged) * followed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonKind {
    Correction,
    Preference,
    Warning,
    #[default]
    Other,
}

impl LessonKind {
    pub fn of(code: &str) -> Self {
        match code {
            "correction" => Self::Correction,
            "preference" => Self::Preference,
            "warning" => Self::Warning,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SelectionInputs {
    pub prompt_match: Option<f64>,
    pub recent_match: Option<f64>,
    pub situation: Option<f64>,
    pub names_match: f64,
    pub words_match: f64,
    pub record: UseRecord,
    pub kind: LessonKind,
    pub situational: bool,
    pub program: bool,
    pub chars: u32,
}

impl SelectionInputs {
    pub fn flat(&self) -> Value {
        let yes = |is: bool| u8::from(is);
        json!({
            "prompt_match": self.prompt_match.unwrap_or(0.0),
            "no_prompt_match": yes(self.prompt_match.is_none()),
            "recent_match": self.recent_match.unwrap_or(0.0),
            "no_recent_match": yes(self.recent_match.is_none()),
            "situation": self.situation.unwrap_or(0.0),
            "no_situation": yes(self.situation.is_none()),
            "names_match": self.names_match,
            "words_match": self.words_match,
            "judged": self.record.judged,
            "applicable": self.record.applicable,
            "told": self.record.told,
            "used": self.record.used,
            "correction": yes(self.kind == LessonKind::Correction),
            "preference": yes(self.kind == LessonKind::Preference),
            "warning": yes(self.kind == LessonKind::Warning),
            "situational": yes(self.situational),
            "program": yes(self.program),
            "chars": self.chars,
        })
    }

    pub fn from_flat(flat: &Value) -> Option<Self> {
        let number = |name: &str| flat.get(name)?.as_f64();
        let yes = |name: &str| number(name).map(|value| value > 0.5);
        let known = |name: &str, missing: &str| {
            let value = number(name)?;
            Some((!yes(missing)?).then_some(value))
        };
        let count = |name: &str| number(name).map(|value| value as i64);
        let kind = match (yes("correction")?, yes("preference")?, yes("warning")?) {
            (true, _, _) => LessonKind::Correction,
            (_, true, _) => LessonKind::Preference,
            (_, _, true) => LessonKind::Warning,
            _ => LessonKind::Other,
        };
        Some(Self {
            prompt_match: known("prompt_match", "no_prompt_match")?,
            recent_match: known("recent_match", "no_recent_match")?,
            situation: known("situation", "no_situation")?,
            names_match: number("names_match")?,
            words_match: number("words_match")?,
            record: UseRecord {
                judged: count("judged")?,
                applicable: count("applicable")?,
                told: count("told")?,
                used: count("used")?,
            },
            kind,
            situational: yes("situational")?,
            program: yes("program")?,
            chars: number("chars")? as u32,
        })
    }
}

#[cfg(test)]
#[path = "selection_inputs_tests.rs"]
mod tests;
