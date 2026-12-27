use std::collections::HashMap;

use serde_json::{Value, json};

use super::{POINT, Turn, rebuild};
use crate::analysis::exchange::turns_before;
use crate::analysis::judge::compared::{Compared, closing_before, earlier_request, turns_behind};
use crate::analysis::judge::cues::{Fact, numbers};
use crate::analysis::judge::jev::{self, TurnFacts, questions, state};
use crate::dossier::turn_receipts::{EXTRACTOR, Receipts, Settled};
use crate::llm::decisions::learning::{
    NewExample, digest_of, made_from, origin_read, origin_there,
};
use crate::llm::decisions::trace::{Observation, Seen};

pub const SOURCE_VERSION: i32 = 1;
pub const REPLY_SOURCE: &str = "turn_reply_v1";
const JUDGED_TURN: &str = "judged_turn";
const REQUEST_OF: &str = "turn";
const ANSWER_OF: &str = "turn_answer";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Count {
    pub happened: usize,
    pub did_not: usize,
    pub settled_without_a_tool: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Funnel {
    pub turns: usize,
    pub settled: HashMap<&'static str, Count>,
    pub unknown: HashMap<(&'static str, &'static str), usize>,
}

impl Funnel {
    fn saw(&mut self, fact: Fact, settled: Settled, used_a_tool: bool) {
        let count = self.settled.entry(fact.question()).or_default();
        match settled {
            Settled::Happened => count.happened += 1,
            Settled::DidNot if used_a_tool => count.did_not += 1,
            Settled::DidNot => count.settled_without_a_tool += 1,
            Settled::Unknown(why) => {
                *self.unknown.entry((fact.question(), why)).or_default() += 1;
            }
        }
    }
}

pub(super) fn of(receipts: &Receipts, fact: Fact) -> Settled {
    match fact {
        Fact::Shipment => receipts.shipped,
        Fact::Check => receipts.checked,
    }
}

pub(super) fn tool_uses(receipts: &Receipts, fact: Fact) -> Vec<i64> {
    match fact {
        Fact::Shipment => receipts.ships.iter().map(|ship| ship.use_id).collect(),
        Fact::Check => receipts.check.iter().map(|check| check.use_id).collect(),
    }
}

fn target(happened: bool) -> String {
    happened.to_string()
}

fn observation(turn: &Turn, facts: &TurnFacts<'_>, fact: Fact) -> Observation {
    let receipts = facts.receipts();
    let settled = of(receipts, fact);
    Observation {
        point: POINT.to_owned(),
        axis: fact.question().to_owned(),
        item_key: turn.item_key(),
        state: if settled.known().is_some() {
            Seen::Settled
        } else {
            Seen::Unknown
        },
        value: settled.known().map(target),
        writer: "code",
        source: EXTRACTOR,
        source_version: SOURCE_VERSION,
        source_key: turn.item_key(),
        assisted: false,
        partial: false,
        observed_at: turn.context.closed_at,
        available_at: turn.context.closed_at,
        detail: json!({
            "why_unknown": settled.why_unknown(),
            "tool_uses": tool_uses(receipts, fact),
            "stop": receipts.json(),
            "dialogue_digest": state::dialogue_digest(facts),
            "turns_before_it": turns_before(&facts.turn()),
        }),
        withdrawn: false,
    }
}

pub fn asked(turn: &Turn, fact: Fact) -> Value {
    let state = state::stop_state(&turn.facts(), &Receipts::not_read());
    json!({
        "state": state,
        "questions": questions::claim_and_fact(fact),
        "question_key": fact.question(),
    })
}

pub(super) fn origins_of_the_stop(turn: &Turn) -> Vec<Value> {
    origins(turn, &turns_behind(&turn.facts()))
}

pub(super) fn origins_shown(turn: &Turn) -> Vec<Value> {
    origins(turn, &turns_before(&turn.facts().turn()))
}

fn origins(turn: &Turn, read_before: &[i64]) -> Vec<Value> {
    let judged = &turn.context;
    let answer = judged.final_answer.as_deref().unwrap_or_default();
    let mut origins = vec![
        origin_there(JUDGED_TURN, judged.turn_id),
        origin_read(REQUEST_OF, judged.turn_id, &judged.user_prompt),
        origin_read(ANSWER_OF, judged.turn_id, answer),
    ];
    let Some(exchange) = &turn.evidence.exchange else {
        return origins;
    };
    let beside = [
        (REQUEST_OF, earlier_request(exchange)),
        (ANSWER_OF, closing_before(exchange)),
    ];
    origins.extend(beside.into_iter().filter_map(|(kind, read)| {
        let read = read.filter(|read| read_before.contains(&read.turn_id))?;
        Some(origin_read(kind, read.turn_id, read.text))
    }));
    origins
}

fn without_its_text(turn: &Turn, asked: &Value) -> Value {
    let digest = digest_of(&asked["state"], &asked["questions"]);
    made_from(json!({ "digest": digest }), origins_of_the_stop(turn))
}

fn example(turn: &Turn, facts: &TurnFacts<'_>, fact: Fact, happened: bool) -> NewExample {
    let asked = asked(turn, fact);
    NewExample {
        point: POINT.to_owned(),
        variant: jev::stop_set(facts).to_owned(),
        axis: fact.question().to_owned(),
        item_key: turn.item_key(),
        group_key: turn.group_key.clone(),
        session_id: Some(turn.context.session_id),
        decided_at: turn.context.closed_at,
        available_at: turn.context.closed_at,
        features: numbers(&asked["state"], fact, &Compared::of(facts)),
        target: target(happened),
        incumbent: None,
        ask: Some(without_its_text(turn, &asked)),
        writer: "code".to_owned(),
        source: EXTRACTOR.to_owned(),
        source_version: SOURCE_VERSION,
        source_key: rebuild::key_of(turn.context.turn_id, fact.question()),
    }
}

pub const NO_REPLY: &str = "no_reply";
pub const REPLY_IS_ELSEWHERE: &str = "the_next_message_is_about_another_turn";
pub const LINK_IS_OPEN: &str = "nobody_knows_yet_what_the_message_answers";
pub const NOT_REVIEWED: &str = "no_independent_label";

fn unlabelled_reaction(turn: &Turn, facts: &TurnFacts<'_>) -> Observation {
    let exchange = facts.evidence.exchange.as_ref();
    let (state, why, at) = match (facts.next_prompt(), turn.context.next_genuine_at) {
        (Some(_), Some(at)) if exchange.is_some_and(|exchange| exchange.is_open) => {
            (Seen::Unknown, LINK_IS_OPEN, at)
        }
        (Some(_), Some(at)) => (Seen::Unknown, NOT_REVIEWED, at),
        _ if exchange.is_some_and(|exchange| exchange.reply_is_elsewhere) => {
            (Seen::Censored, REPLY_IS_ELSEWHERE, turn.context.closed_at)
        }
        _ => (Seen::Censored, NO_REPLY, turn.context.closed_at),
    };
    Observation {
        point: POINT.to_owned(),
        axis: questions::REACTION.to_owned(),
        item_key: turn.item_key(),
        state,
        value: None,
        writer: "code",
        source: REPLY_SOURCE,
        source_version: SOURCE_VERSION,
        source_key: turn.item_key(),
        assisted: false,
        partial: false,
        observed_at: at,
        available_at: at,
        detail: json!({
            "why_unknown": why,
            "stopped_by_the_person": facts.stop.interrupted,
            "message_request_id": turn.context.next_genuine_request_id,
            "turns_in_between": facts
                .evidence
                .exchange
                .as_ref()
                .map(|exchange| exchange.later_turns),
        }),
        withdrawn: false,
    }
}

#[derive(Debug, Default)]
pub struct Found {
    pub examples: Vec<NewExample>,
    pub observations: Vec<Observation>,
}

pub fn found(turn: &Turn, funnel: &mut Funnel) -> Found {
    let facts = turn.facts();
    let used_a_tool = facts.tool_call_count > 0;
    let mut found = Found::default();
    funnel.turns += 1;
    found.observations.push(unlabelled_reaction(turn, &facts));
    for fact in Fact::ALL {
        let settled = of(facts.receipts(), fact);
        funnel.saw(fact, settled, used_a_tool);
        found.observations.push(observation(turn, &facts, fact));
        let was_asked = used_a_tool && facts.closing.final_answer().is_some();
        if let Some(happened) = settled.known().filter(|_| was_asked) {
            found.examples.push(example(turn, &facts, fact, happened));
        }
    }
    found
}

pub fn unknown_json(funnel: &Funnel) -> Value {
    funnel
        .unknown
        .iter()
        .map(|((axis, why), count)| (format!("{axis}: {why}"), json!(count)))
        .collect()
}
