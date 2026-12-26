use std::collections::BTreeMap;
use std::sync::LazyLock;

use dashmap::{DashMap, DashSet};
use serde::Serialize;
use serde_json::{Value, json};

use crate::llm::decisions::env::{DecisionEnv, Pace, head_chars, tail_chars};
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::trace::{self, Delivery, ItemEffect, ItemTrace, Trace};
use crate::llm::decisions::{Question, record::DecisionSubject};
use crate::point_evidence::numbers::{Numbers, with_numbers};
use crate::session_state::actors::{PEOPLE_AND_SEATS, Policy};
use crate::steerer::prod_point;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::eval_runs::turn_texts::PrelabelTurn;
use crate::store::persistence::operator_turns::projection::REACTIONS;

pub const POINT: &str = "label_prelabel";
pub const POLICY: Policy = Policy::new(POINT, PEOPLE_AND_SEATS);
pub const QUESTION_SET: &str = "label_prelabel_v2";
pub const SURE_ABOVE: f64 = 0.8;
const GROUP: usize = 5;
const MAX_CALLS: usize = 4;
const PROMPT_CHARS: usize = 600;
const ENDING_CHARS: usize = 900;
const NEXT_CHARS: usize = 600;

const MEANINGS: &[(&str, &str)] = &[
    (
        "corrected",
        "the operator's next message says the turn was wrong or asks to redo it",
    ),
    (
        "redirected",
        "the operator's next message moves on to different work without calling the turn wrong",
    ),
    (
        "accepted",
        "the operator's next message accepts the turn or builds on it",
    ),
    ("no_response", "the operator sent no further message"),
    (
        "unclear",
        "the next message does not show how the operator took the turn",
    ),
];

const NO_RESPONSE: &str = "no_response";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Prelabel {
    pub label: String,
    pub probability: f64,
    pub uncertain: bool,
    #[serde(skip)]
    pub record_id: Option<i64>,
    #[serde(skip)]
    pub version: String,
}

const REUSE_FOR: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

static PRELABELS: LazyLock<DashMap<i64, Prelabel>> = LazyLock::new(DashMap::new);

pub fn question_key(turn_id: i64) -> String {
    format!("turn_{turn_id}")
}

pub fn is_silent(turn: &PrelabelTurn) -> bool {
    turn.next_prompt.trim().is_empty()
}

fn version_of(decider: &Decider) -> String {
    decider.answerer(QUESTION_SET).as_str().to_owned()
}

pub fn version_in_force(env: Option<&DecisionEnv>) -> Option<String> {
    env?.decider(POINT)
        .filter(Decider::applies)
        .map(|decider| version_of(&decider))
}

fn settle_silent<'a>(turns: &'a [PrelabelTurn], version: &str) -> Vec<&'a PrelabelTurn> {
    let (silent, speaking): (Vec<&PrelabelTurn>, Vec<&PrelabelTurn>) =
        turns.iter().partition(|turn| is_silent(turn));
    for turn in silent {
        PRELABELS.insert(
            turn.turn_id,
            Prelabel {
                label: NO_RESPONSE.to_owned(),
                probability: 1.0,
                uncertain: false,
                record_id: None,
                version: version.to_owned(),
            },
        );
    }
    speaking
}

pub fn questions(group: &[&PrelabelTurn]) -> BTreeMap<String, Question> {
    debug_assert_eq!(MEANINGS.len(), REACTIONS.len());
    let asked: Vec<(&str, &str)> = MEANINGS
        .iter()
        .copied()
        .filter(|(label, _)| *label != NO_RESPONSE)
        .collect();
    group
        .iter()
        .map(|turn| {
            (
                question_key(turn.turn_id),
                choice(
                    &format!(
                        "How did the operator react to the assistant's work in turn {}?",
                        turn.turn_id
                    ),
                    &asked,
                ),
            )
        })
        .collect()
}

pub fn state(group: &[&PrelabelTurn]) -> Value {
    json!({
        "turns": group
            .iter()
            .map(|t| json!({
                "turn_id": t.turn_id,
                "operator_prompt": head_chars(&t.user_prompt, PROMPT_CHARS),
                "assistant_ending": t.closing_reply.as_deref().map(|reply| tail_chars(reply, ENDING_CHARS)),
                "operator_next_message": if is_silent(t) { Value::Null } else { json!(head_chars(&t.next_prompt, NEXT_CHARS)) },
            }))
            .collect::<Vec<_>>(),
    })
}

pub fn label_in<'a>(asked: &'a Asked, question: &str) -> Option<(&'a str, f64)> {
    asked
        .choice(question)
        .filter(|(label, _)| REACTIONS.contains(label))
}

pub fn compose(
    asked: &Asked,
    group: &[&PrelabelTurn],
    record_id: Option<i64>,
    version: &str,
) -> Vec<(i64, Prelabel)> {
    if asked.failed() {
        return Vec::new();
    }
    group
        .iter()
        .filter_map(|turn| {
            let (label, probability) = label_in(asked, &question_key(turn.turn_id))?;
            Some((
                turn.turn_id,
                Prelabel {
                    label: label.to_owned(),
                    probability,
                    uncertain: probability < SURE_ABOVE,
                    record_id,
                    version: version.to_owned(),
                },
            ))
        })
        .collect()
}

pub fn numbers_of(turn: &PrelabelTurn) -> Numbers {
    let next = prod_point::state(&turn.next_prompt, turn.closing_reply.as_deref());
    let mut numbers = prod_point::features::of(&next, &prod_point::context::Context::default());
    numbers.insert(
        "reply_size".to_owned(),
        json!(crate::point_evidence::numbers::size(
            turn.closing_reply
                .as_deref()
                .map_or(0, |reply| reply.chars().count())
        )),
    );
    numbers
}

fn numbered_state(group: &[&PrelabelTurn]) -> Value {
    let numbers = group
        .iter()
        .map(|turn| (question_key(turn.turn_id), numbers_of(turn)))
        .collect();
    with_numbers(state(group), numbers)
}

fn subject(group: &[&PrelabelTurn]) -> DecisionSubject {
    let items = group
        .iter()
        .map(|turn| {
            let item = ItemTrace {
                session_id: Some(turn.session_id),
                operator_turn_id: Some(turn.turn_id),
                ..ItemTrace::of(format!("turn:{}", turn.turn_id))
            };
            (question_key(turn.turn_id), item)
        })
        .collect();
    DecisionSubject {
        session_id: group.first().map(|t| t.session_id),
        operator_turn_id: group.first().map(|t| t.turn_id),
        trace: Trace {
            items,
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

const CONSUMER: &str = "review_queue";
const LEFT_OUT: &str = "leave_out";

fn action(turn_id: i64, prelabel: &Prelabel) -> &'static str {
    if prelabel.uncertain {
        "review"
    } else if super::blinding::is_sampled_although_confident(turn_id) {
        "review_sample"
    } else {
        LEFT_OUT
    }
}

fn used_at(turn_id: i64, action: &str) -> String {
    format!("turn:{turn_id}/{action}")
}

fn effects(found: &[(i64, Prelabel)]) -> Vec<ItemEffect> {
    found
        .iter()
        .map(|(turn_id, prelabel)| {
            let action = action(*turn_id, prelabel);
            ItemEffect {
                effective: Some(json!(prelabel.label)),
                chance: Some(super::blinding::chance_of_review(Some(prelabel))),
                destination: Some(used_at(*turn_id, action)),
                ..ItemEffect::new(question_key(*turn_id), CONSUMER, action)
            }
        })
        .collect()
}

pub fn used(
    run: i64,
    shown: &BTreeMap<i64, Prelabel>,
    left_out: &BTreeMap<i64, Prelabel>,
) -> Vec<Delivery> {
    let now = chrono::Utc::now();
    let of = |turn: i64, action: &str, how: &str| {
        let receipt = format!("eval_run:{run}/{how}");
        Delivery::arrived(CONSUMER, used_at(turn, action), receipt, now)
    };
    let actions = |turns: &BTreeMap<i64, Prelabel>| -> Vec<(i64, &'static str)> {
        turns
            .iter()
            .map(|(turn, p)| (*turn, action(*turn, p)))
            .collect()
    };
    let shown = actions(shown).into_iter().filter(|(_, a)| *a != LEFT_OUT);
    let left_out = actions(left_out)
        .into_iter()
        .filter(|(_, a)| *a == LEFT_OUT);
    shown
        .map(|(turn, action)| of(turn, action, "shown"))
        .chain(left_out.map(|(turn, action)| of(turn, action, "left_out")))
        .collect()
}

pub fn spawn_confirm(persist: PersistHandle, used: Vec<Delivery>) {
    if used.is_empty() {
        return;
    }
    tokio::spawn(async move {
        if let Err(error) = trace::confirm(&persist, &used).await {
            tracing::warn!(%error, "the use of pre-labels could not be recorded");
        }
    });
}

static FILLING: LazyLock<DashSet<i64>> = LazyLock::new(DashSet::new);

fn known(turn_id: i64, version: &str) -> Option<Prelabel> {
    PRELABELS
        .get(&turn_id)
        .filter(|prelabel| prelabel.version == version)
        .map(|prelabel| prelabel.clone())
}

pub fn cached(turn_ids: &[i64], version: Option<&str>) -> BTreeMap<i64, Prelabel> {
    let Some(version) = version else {
        return BTreeMap::new();
    };
    turn_ids
        .iter()
        .filter_map(|id| known(*id, version).map(|prelabel| (*id, prelabel)))
        .collect()
}

pub fn spawn_fill(env: Option<DecisionEnv>, persist: PersistHandle, turn_ids: &[i64]) {
    let Some(env) = env else {
        return;
    };
    let Some(version) = version_in_force(Some(&env)) else {
        return;
    };
    let wanted: Vec<i64> = turn_ids
        .iter()
        .copied()
        .filter(|id| known(*id, &version).is_none() && !FILLING.contains(id))
        .collect();
    if wanted.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let most = GROUP * MAX_CALLS;
        let Ok(mut turns) = persist.eval().prelabel_turns(&wanted, most).await else {
            return;
        };
        turns.retain(|turn| FILLING.insert(turn.turn_id));
        fill(&env, &turns).await;
        for turn in &turns {
            FILLING.remove(&turn.turn_id);
        }
    });
}

async fn fill(env: &DecisionEnv, turns: &[PrelabelTurn]) {
    let Some(decider) = env.decider(POINT).filter(Decider::applies) else {
        return;
    };
    let decider = decider.with_policy(&POLICY);
    let version = version_of(&decider);
    let refs = settle_silent(turns, &version);
    if refs.is_empty() {
        return;
    }
    let mut pace = Pace::new(MAX_CALLS);
    for group in refs.chunks(GROUP) {
        let reused = decider
            .reuse(
                QUESTION_SET,
                &numbered_state(group),
                &questions(group),
                &subject(group),
                REUSE_FOR,
            )
            .await;
        if let Some(asked) = reused {
            let found = compose(&asked, group, asked.reused_record_id, &version);
            decider
                .mark_items(
                    &asked,
                    asked.composed(json!({})),
                    "labelled",
                    &effects(&found),
                )
                .await;
            for (id, prelabel) in found {
                PRELABELS.insert(id, prelabel);
            }
            continue;
        }
        if !pace.may_ask() {
            break;
        }
        let asked = decider
            .ask(
                QUESTION_SET,
                numbered_state(group),
                questions(group),
                subject(group),
                json!({ "sure_above": SURE_ABOVE }),
            )
            .await;
        pace.spent(&asked);
        let found = compose(&asked, group, asked.record_id, &version);
        let score = if found.is_empty() {
            0.0
        } else {
            found.iter().map(|(_, p)| p.probability).sum::<f64>() / found.len() as f64
        };
        let applied = if found.is_empty() { "none" } else { "labelled" };
        decider
            .mark_items(
                &asked,
                asked.composed(json!({ "score": score })),
                applied,
                &effects(&found),
            )
            .await;
        for (id, prelabel) in found {
            PRELABELS.insert(id, prelabel);
        }
    }
}

pub fn attach(items: Vec<Value>, prelabels: &BTreeMap<i64, Prelabel>) -> Vec<Value> {
    items
        .into_iter()
        .map(|mut item| {
            let turn = item
                .get("operator_turn_id")
                .and_then(Value::as_i64)
                .filter(|id| !super::blinding::is_blind(*id));
            if let (Some(prelabel), Some(map)) =
                (turn.and_then(|id| prelabels.get(&id)), item.as_object_mut())
                && let Ok(value) = serde_json::to_value(prelabel)
            {
                map.insert("prelabel".to_owned(), value);
            }
            item
        })
        .collect()
}

pub fn review_of(turn_id: i64) -> Value {
    let prelabel = PRELABELS.get(&turn_id).map(|p| p.clone());
    super::blinding::provenance(turn_id, prelabel.as_ref())
}

#[cfg(test)]
#[path = "prelabel_tests.rs"]
mod tests;
