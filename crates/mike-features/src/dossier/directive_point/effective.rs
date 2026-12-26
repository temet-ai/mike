use std::collections::BTreeMap;

use chrono::DateTime;
use serde_json::Value;

use super::compose::{Answer as Said, DECIDE_AT, Decision, entries};
use super::state::{Unit, units};
use crate::dossier::entries::directives::polarity_of;
use crate::llm::decisions::Answer;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::this_answer::this_answer;
use crate::point_evidence::place::Place;
use crate::store::persistence::dossier_entries::DirectiveSourceRow;

fn unit_of(ask: &Value, key: &str) -> Option<Unit> {
    let item = ask.pointer("/state/units")?.get(key)?;
    let sentence = item.get("sentence")?.as_str()?;
    let class = item.get("action_class")?.as_str()?;
    let source = DirectiveSourceRow {
        turn_id: 0,
        session_id: 0,
        start_request_id: 0,
        user_prompt: sentence.to_owned(),
        created_at: DateTime::UNIX_EPOCH,
    };
    let mut unit = units(&[source])
        .into_iter()
        .find(|unit| unit.class == class)?;
    unit.scope.place = Place::from_code_name(item.get("written_as")?.as_str()?);
    Some(unit)
}

fn said(answers: &BTreeMap<String, Answer>, key: &str) -> Option<Said> {
    let asked = Asked::answered(answers.clone());
    let (chosen, probability) = asked.choice(key)?;
    let decision = Decision::parse(chosen)?;
    Some(if probability >= DECIDE_AT {
        Said::Decided(decision)
    } else {
        Said::Unsure
    })
}

pub fn acts_as(unit: &Unit, said: Said) -> Option<&'static str> {
    let in_force: Vec<String> = entries(std::slice::from_ref(unit), |_| said)
        .into_iter()
        .filter(|entry| !entry.withdrawn)
        .filter_map(|entry| polarity_of(&entry.data).map(str::to_owned))
        .collect();
    let holds = |polarity: &str| in_force.iter().any(|held| held == polarity);
    if holds("forbid") {
        Some("forbids")
    } else if holds("allow") {
        Some("authorises_now")
    } else {
        matches!(said, Said::Decided(_)).then_some("neither")
    }
}

pub fn as_mike_would_act(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, _) = this_answer(answers, ask)?;
    acts_as(&unit_of(ask, key)?, said(answers, key)?).map(str::to_owned)
}
