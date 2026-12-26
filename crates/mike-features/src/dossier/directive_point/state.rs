use serde_json::{Map, Value, json};

use super::questions::key;
use crate::dossier::entries::directives::{DirectiveMatch, Polarity, extract};
use crate::llm::decisions::text::head_chars;
use crate::store::persistence::dossier_entries::{DirectiveSourceRow, DirectiveUnit, SourceRef};

const SENTENCE_CHARS: usize = 400;
const TURN_CHARS: usize = 800;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub source: DirectiveSourceRow,
    pub class: &'static str,
    pub sentence: String,
    pub readings: Vec<DirectiveMatch>,
}

impl Unit {
    pub fn stored(&self) -> DirectiveUnit {
        DirectiveUnit {
            source_ref: SourceRef::request(self.source.start_request_id).to_string(),
            class: self.class.to_owned(),
        }
    }

    pub fn place(&self) -> (i64, &'static str, usize) {
        let at = self.readings.first().map_or(0, |found| found.span.0);
        (self.source.start_request_id, self.class, at)
    }

    pub fn reading(&self, polarity: Polarity) -> Option<&DirectiveMatch> {
        self.readings
            .iter()
            .find(|found| found.polarity == polarity)
    }

    pub fn is_of_the_same_directive(&self, other: &Unit) -> bool {
        self.source.start_request_id == other.source.start_request_id && self.class == other.class
    }
}

pub fn sentence_around(text: &str, span: (usize, usize)) -> String {
    let chars: Vec<char> = text.chars().collect();
    let ends = |i: usize| match chars[i] {
        '!' | '?' | '\n' => true,
        '.' => {
            let before = i > 0 && chars[i - 1] == '.';
            let after = chars.get(i + 1) == Some(&'.');
            !before && !after
        }
        _ => false,
    };
    let from = span.0.min(chars.len());
    let to = span.1.min(chars.len()).max(from);
    let start = (0..from).rev().find(|&i| ends(i)).map_or(0, |i| i + 1);
    let end = (to..chars.len())
        .find(|&i| ends(i))
        .map_or(chars.len(), |i| i + 1);
    chars[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn units(sources: &[DirectiveSourceRow]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for source in sources {
        let first = out.len();
        for found in extract(&source.user_prompt) {
            let sentence = sentence_around(&source.user_prompt, found.span);
            let known = out[first..]
                .iter_mut()
                .find(|unit| unit.class == found.class && unit.sentence == sentence);
            match known {
                Some(unit) => unit.readings.push(found),
                None => out.push(Unit {
                    source: source.clone(),
                    class: found.class,
                    sentence,
                    readings: vec![found],
                }),
            }
        }
    }
    out
}

pub fn state(group: &[&Unit]) -> Value {
    let units: Map<String, Value> = group
        .iter()
        .enumerate()
        .map(|(i, unit)| {
            (
                key(i),
                json!({
                    "action_class": unit.class,
                    "sentence": head_chars(&unit.sentence, SENTENCE_CHARS),
                    "turn": head_chars(&unit.source.user_prompt, TURN_CHARS),
                }),
            )
        })
        .collect();
    json!({ "units": units })
}
