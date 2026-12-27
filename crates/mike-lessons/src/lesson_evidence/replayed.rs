use std::collections::BTreeMap;

use serde_json::Value;

use crate::lesson_proposer::placement::home_it_can_have;
use crate::lesson_proposer::placement_pick::{
    COVERED_KEY, HOME_KEY, NO_DOCUMENT, PERSONA_KEY, home_from, is_a_persona,
};
use crate::lesson_proposer::relate::Relation;
use crate::lesson_proposer::relate_pick::{self, LESSON_CHARS, relation_from, sure_enough};
use crate::lesson_proposer::topic_pick::{self, MIN_TOPIC, NEW_KEY};
use crate::lesson_proposer::{audience_pass, shape_gate};
use crate::lesson_relations::decide::{
    self, CITES_KEY, MIN_RELATION, RELATION_KEY, UNRELATED, names_the_lesson,
};
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::{Composer, Effective};
use crate::llm::decisions::point::Asked;
use crate::recall_injector::topic as recall;

const VERSION: u32 = 1;

const READINGS: [(&str, &str, Effective); 10] = [
    (topic_pick::POINT, "lesson_*", topic),
    (decide::POINT, RELATION_KEY, relation),
    (decide::POINT, CITES_KEY, cites),
    (shape_gate::POINT, "lesson_*", shape),
    (audience_pass::POINT, "audience_*", audience),
    (recall::POINT, "typed_*", recalled),
    (relate_pick::POINT, "relation_*", related),
    (relate_pick::POINT, HOME_KEY, home),
    (relate_pick::POINT, COVERED_KEY, covered),
    (relate_pick::POINT, PERSONA_KEY, persona),
];

pub fn composers() -> Vec<Composer> {
    READINGS
        .into_iter()
        .map(|(point, axis, effective)| Composer {
            point,
            axis,
            version: VERSION,
            effective,
        })
        .collect()
}

fn heard(answers: &BTreeMap<String, Answer>) -> Option<Asked> {
    let asked = Asked::answered(answers.clone());
    (!asked.failed()).then_some(asked)
}

fn key_of<'a>(answers: &'a BTreeMap<String, Answer>, prefix: &str) -> Option<(&'a str, &'a str)> {
    answers
        .keys()
        .find_map(|key| Some((key.as_str(), key.strip_prefix(prefix)?)))
}

fn yes_or_no(read: Option<bool>) -> Option<String> {
    read.map(|yes| yes.to_string())
}

fn topic(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, question) = ask.get("questions")?.as_object()?.iter().next()?;
    let asked = heard(answers)?;
    let (option, p) = asked.choice(key)?;
    let offered = question.get("criteria")?.get(option).is_some();
    let taken = if offered && p >= MIN_TOPIC {
        option
    } else {
        NEW_KEY
    };
    Some(taken.to_owned())
}

fn relation(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    let asked = heard(answers)?;
    let (kind, p) = asked.choice(RELATION_KEY)?;
    let taken = if p >= MIN_RELATION { kind } else { UNRELATED };
    Some(taken.to_owned())
}

fn cites(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    yes_or_no(names_the_lesson(&heard(answers)?))
}

fn shape(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    let (key, _) = key_of(answers, "lesson_")?;
    yes_or_no(shape_gate::states_a_rule(heard(answers)?.noul(key)?))
}

fn audience(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    let (_, id) = key_of(answers, "audience_")?;
    let decided = audience_pass::audience_of(&heard(answers)?, id.parse().ok()?)?;
    Some(decided.audience.code().to_owned())
}

fn recalled(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, _) = key_of(answers, "typed_")?;
    let asked = heard(answers)?;
    asked.choice(key)?;
    let catalog: Vec<String> = ask["state"]["catalog_topics"]
        .as_array()?
        .iter()
        .filter_map(|topic| topic.as_str().map(str::to_owned))
        .collect();
    let meant = recall::meant(&asked, key, &catalog).map_or(recall::NONE_KEY, |(topic, _)| topic);
    Some(meant.to_owned())
}

fn whole(text: &Value) -> Option<&str> {
    text.as_str()
        .filter(|text| text.chars().count() < LESSON_CHARS)
}

fn related(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let (key, id) = key_of(answers, "relation_")?;
    let id: i64 = id.parse().ok()?;
    let asked = heard(answers)?;
    let (code, p) = asked.choice(key)?;
    let chosen = relation_from(code)?;
    let read = if chosen == Relation::Skip {
        let stored = ask["state"]["stored_lessons"]
            .as_array()?
            .iter()
            .find(|lesson| lesson["lesson_id"] == id)?;
        sure_enough(
            chosen,
            p,
            whole(&ask["state"]["new_lesson"])?,
            whole(&stored["text"])?,
        )
    } else {
        sure_enough(chosen, p, "", "")
    };
    Some(read.code().to_owned())
}

fn is_a_shown_document(path: &str, ask: &Value) -> bool {
    path != NO_DOCUMENT
        && ask["questions"][COVERED_KEY]["criteria"]
            .get(path)
            .is_some()
}

fn covered(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let asked = heard(answers)?;
    home_from(asked.choice(HOME_KEY)?.0)?;
    let (path, _) = asked.choice(COVERED_KEY)?;
    let taken = if is_a_shown_document(path, ask) {
        path
    } else {
        NO_DOCUMENT
    };
    Some(taken.to_owned())
}

fn home(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    let asked = heard(answers)?;
    let chosen = home_from(asked.choice(HOME_KEY)?.0)?;
    let is_covered = asked
        .choice(COVERED_KEY)
        .is_some_and(|(path, _)| is_a_shown_document(path, ask));
    let is_persona = is_a_persona(&asked) == Some(true);
    Some(
        home_it_can_have(chosen, is_persona, is_covered)
            .code()
            .to_owned(),
    )
}

fn persona(answers: &BTreeMap<String, Answer>, _ask: &Value) -> Option<String> {
    yes_or_no(is_a_persona(&heard(answers)?))
}

#[cfg(test)]
#[path = "replayed_tests.rs"]
mod tests;
