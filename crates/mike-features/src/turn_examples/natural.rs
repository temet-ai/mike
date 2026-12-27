use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::live::{Asked, LiveAnswers};
use super::outcomes::{self, Made};
use super::said_outright::{Outright, said_about};
use super::{POINT, Turn, asked_act, claims, facts, links, rebuild};
use crate::analysis::judge::compared::Compared;
use crate::analysis::judge::cues::{Fact, with_numbers};
use crate::analysis::judge::jev::questions::{CHECKED, DELIVERY, FINDS_FAULT, REACTION, SHIPPED};
use crate::analysis::judge::jev::{self, state};
use crate::analysis::judge::two_axis::Reaction;
use crate::llm::decisions::learning::{NewExample, digest_of, features_of, made_from, origin_read};
use crate::llm::decisions::trace::keys::message_key;
use crate::llm::decisions::trace::{Observation, Seen};
use crate::steerer::correction_classifier;
use crate::steerer::correction_classifier::questions::CORRECTS;
use crate::wire::genuine::PromptAuthor;

pub const SOURCE_VERSION: i32 = 1;
pub const ASKED_ACT: &str = "turn_asked_act_v1";
pub const REPLY_WORDS: &str = "turn_reply_words_v1";
pub const CLAIM_WORDS: &str = "turn_claim_words_v1";

pub const STORED_LAST: &str = outcomes::READ;

pub const SOURCES: [(&str, &str); 7] = [
    (POINT, outcomes::DIRECT),
    (POINT, ASKED_ACT),
    (POINT, CLAIM_WORDS),
    (POINT, REPLY_WORDS),
    (correction_classifier::POINT, REPLY_WORDS),
    (correction_classifier::POINT, links::SOURCE),
    (POINT, STORED_LAST),
];

fn calls_made(turn: &Turn) -> usize {
    usize::try_from(turn.context.tool_call_count).unwrap_or(0)
}

fn open_facts(turn: &Turn) -> Vec<Fact> {
    let facts = turn.facts();
    if facts.closing.final_answer().is_none() || facts.tool_call_count == 0 {
        return Vec::new();
    }
    jev::open(&facts).facts()
}

pub fn with_calls(turns: &[Turn]) -> Vec<i64> {
    turns
        .iter()
        .filter(|turn| calls_made(turn) > 0)
        .filter(|turn| {
            !open_facts(turn).is_empty()
                || asked_act::acts_asked(turn).is_some()
                || claims::needs_the_output(turn)
        })
        .map(|turn| turn.context.turn_id)
        .collect()
}

fn about_the_stop(turn: &Turn, key: &str) -> Value {
    let facts = turn.facts();
    json!({
        "state": state::stop_state(&facts, facts.receipts()),
        "questions": jev::stop_questions(&facts, jev::open(&facts)),
        "question_key": key,
    })
}

fn about_the_reply(turn: &Turn, key: &str) -> Option<Value> {
    let facts = turn.facts();
    let next = facts.next_prompt()?;
    let questions = if key == CORRECTS {
        correction_classifier::questions::questions()
    } else {
        jev::reply_questions(&next)
    };
    Some(json!({
        "state": state::reply_state(&facts, &next),
        "questions": questions,
        "question_key": key,
    }))
}

pub fn asked(turn: &Turn, key: &str) -> Option<Value> {
    match key {
        REACTION | FINDS_FAULT | CORRECTS => about_the_reply(turn, key),
        DELIVERY | SHIPPED | CHECKED => Some(about_the_stop(turn, key)),
        _ => Fact::ALL
            .iter()
            .any(|fact| fact.question() == key)
            .then(|| about_the_stop(turn, key)),
    }
}

struct Label<'a> {
    point: &'a str,
    variant: &'a str,
    axis: &'a str,
    item_key: String,
    source: &'static str,
    target: String,
    known_at: DateTime<Utc>,
    origins: Vec<Value>,
    detail: Value,
}

impl Label<'_> {
    fn numbers(&self, turn: &Turn, asked: &Value) -> Value {
        let state = asked["state"].clone();
        let is_about_the_stop = ![REACTION, FINDS_FAULT, CORRECTS].contains(&self.axis);
        if is_about_the_stop {
            let facts = turn.facts();
            let open = jev::open(&facts).facts();
            let compared = Compared::of(&facts);
            return features_of(self.axis, &with_numbers(state, &open, &compared));
        }
        features_of(self.axis, &state)
    }

    fn example(&self, turn: &Turn, live: &LiveAnswers) -> Option<NewExample> {
        let asked = asked(turn, self.axis)?;
        let digest = digest_of(&asked["state"], &asked["questions"]);
        let answered = live.to(Asked {
            point: self.point,
            variant: self.variant,
            axis: self.axis,
            item_key: &self.item_key,
        });
        let decided_at = answered.map_or(self.known_at, |live| live.asked_at);
        Some(NewExample {
            point: self.point.to_owned(),
            variant: self.variant.to_owned(),
            axis: self.axis.to_owned(),
            item_key: self.item_key.clone(),
            group_key: turn.group_key.clone(),
            session_id: Some(turn.context.session_id),
            decided_at,
            available_at: self.known_at.max(decided_at),
            features: self.numbers(turn, &asked),
            target: self.target.clone(),
            incumbent: answered.map(|live| live.answer.clone()),
            ask: Some(made_from(json!({ "digest": digest }), self.origins.clone())),
            writer: "code".to_owned(),
            source: self.source.to_owned(),
            source_version: SOURCE_VERSION,
            source_key: rebuild::key_of(turn.context.turn_id, self.axis),
        })
    }

    fn observation(&self) -> Observation {
        Observation {
            point: self.point.to_owned(),
            axis: self.axis.to_owned(),
            item_key: self.item_key.clone(),
            state: Seen::Settled,
            value: Some(self.target.clone()),
            writer: "code",
            source: self.source,
            source_version: SOURCE_VERSION,
            source_key: self.item_key.clone(),
            assisted: false,
            partial: true,
            observed_at: self.known_at,
            available_at: self.known_at,
            detail: self.detail.clone(),
            withdrawn: false,
        }
    }
}

fn still_open(turn: &Turn, fact: Fact, why: &str) -> Observation {
    Observation {
        point: POINT.to_owned(),
        axis: fact.question().to_owned(),
        item_key: turn.item_key(),
        state: Seen::Unknown,
        value: None,
        writer: "code",
        source: outcomes::DIRECT,
        source_version: SOURCE_VERSION,
        source_key: turn.item_key(),
        assisted: false,
        partial: true,
        observed_at: turn.context.closed_at,
        available_at: turn.context.closed_at,
        detail: json!({ "why_unknown": why }),
        withdrawn: false,
    }
}

fn of_the_stop<'a>(
    turn: &Turn,
    (axis, source): (&'a str, &'static str),
    (target, detail): (String, Value),
) -> Label<'a> {
    Label {
        point: POINT,
        variant: jev::stop_set(&turn.facts()),
        axis,
        item_key: turn.item_key(),
        source,
        target,
        known_at: turn.context.closed_at,
        origins: facts::origins_of_the_stop(turn),
        detail,
    }
}

type Question = (&'static str, &'static str, &'static str);

fn of_the_reply(turn: &Turn) -> Vec<Label<'static>> {
    let (Some(said), Some(known_at)) = (said_about(turn), turn.context.next_genuine_at) else {
        return Vec::new();
    };
    let raw = turn
        .context
        .next_genuine_text
        .as_deref()
        .unwrap_or_default();
    let mut origins = facts::origins_shown(turn);
    origins.push(origin_read("turn", said.message_turn_id, raw));
    let label = |(point, variant, axis): Question, item_key: String, target: String| Label {
        point,
        variant,
        axis,
        item_key,
        source: REPLY_WORDS,
        target,
        known_at,
        origins: origins.clone(),
        detail: json!({ "message_turn_id": said.message_turn_id }),
    };
    let finds_fault = said.outright == Outright::Rejects;
    let reaction = if finds_fault {
        Reaction::Corrected
    } else {
        Reaction::Accepted
    };
    let set = jev::reply_set(&said.next);
    let mut labels = vec![
        label(
            (POINT, set, REACTION),
            turn.item_key(),
            reaction.code().to_owned(),
        ),
        label(
            (POINT, set, FINDS_FAULT),
            turn.item_key(),
            finds_fault.to_string(),
        ),
    ];
    let message = turn.context.next_genuine_request_id;
    let of_the_message = message
        .filter(|_| turn.context.asker == PromptAuthor::Person)
        .and_then(|message| message_key(Some(message), Some(turn.context.turn_id), None));
    labels.extend(of_the_message.map(|item_key| {
        let set = correction_classifier::QUESTION_SET;
        let question = (correction_classifier::POINT, set, CORRECTS);
        label(question, item_key, finds_fault.to_string())
    }));
    labels
}

#[derive(Debug, Default)]
pub struct Natural {
    pub examples: Vec<NewExample>,
    pub observations: Vec<Observation>,
    pub compared: usize,
}

impl Natural {
    pub fn take_all(&mut self, examples: impl IntoIterator<Item = NewExample>) {
        for example in examples {
            self.compared += usize::from(example.incumbent.is_some());
            self.examples.push(example);
        }
    }

    fn take(&mut self, turn: &Turn, live: &LiveAnswers, label: &Label<'_>) {
        self.observations.push(label.observation());
        self.take_all(label.example(turn, live));
    }

    fn read_the_calls(&mut self, turn: &Turn, live: &LiveAnswers, made: &Made) {
        let calls_made = calls_made(turn);
        for fact in open_facts(turn) {
            match made.outcome(calls_made, fact) {
                Ok(found) => {
                    let detail = json!({ "tool_uses": found.tool_uses });
                    let target = (found.happened.to_string(), detail);
                    let label = of_the_stop(turn, (fact.question(), found.source), target);
                    self.take(turn, live, &label);
                }
                Err(why) => self.observations.push(still_open(turn, fact, why)),
            }
        }
        let delivery = asked_act::acts_asked(turn)
            .and_then(|acts| Some((asked_act::delivery(&acts, made, calls_made)?, acts)));
        if let Some((delivery, acts)) = delivery {
            let asked: Vec<&str> = acts.iter().map(|act| act.code()).collect();
            let target = (delivery.code().to_owned(), json!({ "asked": asked }));
            self.take(
                turn,
                live,
                &of_the_stop(turn, (DELIVERY, ASKED_ACT), target),
            );
        }
    }

    fn read_the_claims(&mut self, turn: &Turn, live: &LiveAnswers, made: Option<&Made>) {
        for fact in Fact::ALL {
            if let Some(claimed) = claims::claimed(turn, fact, made) {
                let target = (claimed.to_string(), json!({}));
                let question = (claims::question(fact), CLAIM_WORDS);
                self.take(turn, live, &of_the_stop(turn, question, target));
            }
        }
    }

    pub fn add(&mut self, turn: &Turn, live: &LiveAnswers, made: &HashMap<i64, Made>) {
        let made = made.get(&turn.context.turn_id);
        if let Some(made) = made {
            self.read_the_calls(turn, live, made);
        }
        self.read_the_claims(turn, live, made);
        for label in of_the_reply(turn) {
            self.take(turn, live, &label);
        }
    }
}

#[cfg(test)]
#[path = "natural_tests.rs"]
mod tests;
