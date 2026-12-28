use serde_json::{Map, Value, json};

use super::meaning;
use super::questions::key;
use super::scope::{Scope, matched_text};
use crate::dossier::entries::directives::{DirectiveMatch, Polarity, extract};
use crate::llm::decisions::text::head_chars;
use crate::point_evidence::place::{byte_span, place_of};
use crate::store::persistence::dossier_entries::{DirectiveSourceRow, DirectiveUnit, SourceRef};

pub(super) const SENTENCE_CHARS: usize = 400;
const TURN_CHARS: usize = 800;
const EARLIER_CHARS: usize = 200;
const EARLIER_KEPT: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub source: DirectiveSourceRow,
    pub class: &'static str,
    pub sentence: String,
    pub readings: Vec<DirectiveMatch>,
    pub scope: Scope,
    pub earlier: Vec<String>,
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

    pub(super) fn means_another_action(&self) -> bool {
        meaning::means_another_action(self.class, &self.sentence)
    }

    pub(super) fn may_be_granted(&self) -> bool {
        self.scope.may_grant() && !self.means_another_action()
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

fn unit_of(
    source: &DirectiveSourceRow,
    found: DirectiveMatch,
    sentence: String,
    all: &[DirectiveMatch],
) -> Unit {
    let prompt = &source.user_prompt;
    let words = |found: &DirectiveMatch| matched_text(prompt, &byte_span(prompt, found.span));
    let of_other_actions = all
        .iter()
        .filter(|other| other.polarity == Polarity::Forbid && other.class != found.class)
        .map(words);
    let matched: Vec<&str> = std::iter::once(words(&found))
        .chain(of_other_actions)
        .collect();
    let place = place_of(prompt, &byte_span(prompt, found.span));
    let scope =
        Scope::read(&sentence, matched[0], place).beside_other_prohibitions(&sentence, &matched);
    Unit {
        source: source.clone(),
        class: found.class,
        sentence,
        readings: vec![found],
        scope,
        earlier: Vec::new(),
    }
}

fn units_in(source: &DirectiveSourceRow) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let all = extract(&source.user_prompt);
    for found in all.iter().cloned() {
        let sentence = sentence_around(&source.user_prompt, found.span);
        let known = out
            .iter_mut()
            .find(|unit| unit.class == found.class && unit.sentence == sentence);
        match known {
            Some(unit) => unit.readings.push(found),
            None => out.push(unit_of(source, found, sentence, &all)),
        }
    }
    out
}

fn said_before(earlier: &[Unit], unit: &Unit) -> Vec<String> {
    let mut said: Vec<String> = earlier
        .iter()
        .rev()
        .filter(|before| {
            before.class == unit.class
                && before.source.session_id == unit.source.session_id
                && before.source.start_request_id < unit.source.start_request_id
                && before.scope.may_grant()
        })
        .take(EARLIER_KEPT)
        .map(|before| head_chars(&before.sentence, EARLIER_CHARS).to_owned())
        .collect();
    said.reverse();
    said
}

pub fn units(sources: &[DirectiveSourceRow]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    for source in sources {
        let mut found = units_in(source);
        for unit in &mut found {
            unit.earlier = said_before(&out, unit);
        }
        out.extend(found);
    }
    out
}

pub fn item(unit: &Unit) -> Value {
    json!({
        "action_class": unit.class,
        "sentence": head_chars(&unit.sentence, SENTENCE_CHARS),
        "turn": head_chars(&unit.source.user_prompt, TURN_CHARS),
        "written_as": unit.scope.place.code_name(),
        "condition": unit.scope.condition,
        "earlier_on_this_action": unit.earlier,
    })
}

pub fn state(group: &[&Unit]) -> Value {
    let units: Map<String, Value> = group
        .iter()
        .enumerate()
        .map(|(i, unit)| (key(i), item(unit)))
        .collect();
    json!({ "units": units })
}
