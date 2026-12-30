mod candidates;
pub mod evidence;
mod features;

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::llm::decisions::point::{Asked, Decider, choice};
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::text::{head_chars, tail_chars};
use crate::llm::decisions::trace::{ByRule, ItemEffect, LEARNING, SourceRef, Trace};
use crate::llm::decisions::{Answer, Question};

pub use crate::store::persistence::mailbox::ReplyOrigin;
pub use candidates::{Candidate, Reply};

pub const POINT: &str = "mail_reply_link";
pub const QUESTION_SET: &str = "mail_reply_link_v1";
pub const CONSUMER: &str = "mail_thread";
pub const NEWEST_SINCE_SENT: &str = "newest_since_last_sent";
pub const WHICH: &str = "which";
pub const NONE: &str = "none";
const NOTHING_DONE: &str = "none";
const NOT_THE_NEWEST: &str = "newest_message_counts";
const BY_RULE: &str = "by_rule";
const MESSAGES: &str = "messages_from_the_colleague_oldest_first";
pub const NONE_FROM: f64 = 0.5;
const NEWEST_SHOWN_LONG: usize = 2;
const BODY_CHARS: usize = 600;
const OLDER_BODY_CHARS: usize = 150;
const REPLY_CHARS: usize = 800;

#[derive(Debug, Deserialize)]
pub struct LinkRequest {
    pub sender: Uuid,
    pub reply: String,
    #[serde(default)]
    pub candidates: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Linked {
    Newest { id: Uuid },
    Message { id: Uuid, probability: f64 },
    Nothing { probability: f64 },
    Unanswered,
}

#[derive(Debug, Serialize)]
pub struct LinkAnswer {
    pub in_reply_to: Option<Uuid>,
    pub decided_by: &'static str,
    pub probability: Option<f64>,
}

pub fn key(position: usize) -> String {
    format!("m{}", position + 1)
}

fn each_message(candidates: &[Candidate]) -> Vec<(String, String)> {
    candidates
        .iter()
        .enumerate()
        .map(|(at, _)| {
            let message = key(at);
            let means = format!("The reply answers message {message}.");
            (message, means)
        })
        .collect()
}

fn which(options: &[(String, String)]) -> Question {
    let listed: Vec<(&str, &str)> = options
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    choice(
        "A session is replying to a colleague. Which of the colleague's earlier messages to it does the reply answer?",
        &listed,
    )
}

pub fn questions(candidates: &[Candidate]) -> BTreeMap<String, Question> {
    let mut options = each_message(candidates);
    options.push((
        NONE.to_owned(),
        "The reply answers none of these messages; it starts a new subject.".to_owned(),
    ));
    BTreeMap::from([(WHICH.to_owned(), which(&options))])
}

fn shown_of(at: usize, messages: usize) -> usize {
    if messages - at <= NEWEST_SHOWN_LONG {
        BODY_CHARS
    } else {
        OLDER_BODY_CHARS
    }
}

pub fn state(reply: &str, candidates: &[Candidate]) -> Value {
    let messages: Vec<Value> = candidates
        .iter()
        .enumerate()
        .map(|(at, c)| {
            json!({
                "id": key(at),
                "queued_at": c.queued_at.format("%H:%M").to_string(),
                "body": head_chars(&c.body, shown_of(at, candidates.len())),
            })
        })
        .collect();
    json!({
        "reply": tail_chars(reply, REPLY_CHARS),
        MESSAGES: messages,
    })
}

fn applied(answer: &Answer, candidates: usize) -> Option<(String, f64)> {
    let Answer::Choice {
        choice,
        probabilities,
        confidence,
    } = answer
    else {
        return None;
    };
    let newest = key(candidates.checked_sub(1)?);
    if let Some(sure) = confidence {
        let offered = choice == NONE || (0..candidates).any(|at| key(at) == *choice);
        return offered.then(|| (choice.clone(), *sure));
    }
    let none = match probabilities.get(NONE) {
        Some(share) => *share,
        None if choice == NONE => 1.0,
        None => 0.0,
    };
    let known = choice == NONE || (0..candidates).any(|at| probabilities.contains_key(&key(at)));
    if none >= NONE_FROM {
        Some((NONE.to_owned(), none))
    } else {
        known.then_some((newest, 1.0 - none))
    }
}

pub fn compose(asked: &Asked, candidates: &[Candidate]) -> Linked {
    if asked.failed() {
        return Linked::Unanswered;
    }
    let Some((picked, probability)) = asked
        .answers
        .get(WHICH)
        .and_then(|answer| applied(answer, candidates.len()))
    else {
        return Linked::Unanswered;
    };
    if picked == NONE {
        return Linked::Nothing { probability };
    }
    (0..candidates.len())
        .find(|at| key(*at) == picked)
        .map_or(Linked::Unanswered, |at| Linked::Message {
            id: candidates[at].id,
            probability,
        })
}

pub fn effective(answers: &BTreeMap<String, Answer>, ask: &Value) -> Option<String> {
    if let Some(by_rule) = ask[BY_RULE].as_str() {
        return Some(by_rule.to_owned());
    }
    let offered = ask["state"][MESSAGES].as_array()?.len();
    applied(answers.get(WHICH)?, offered).map(|(picked, _)| picked)
}

pub fn asked_again(reply: &str, candidates: &[Candidate]) -> Value {
    json!({
        "state": state(reply, candidates),
        "questions": questions(candidates),
        BY_RULE: settled(candidates).map(|_| key(candidates.len() - 1)),
    })
}

pub fn settled(candidates: &[Candidate]) -> Option<Linked> {
    let newest = candidates.last()?;
    newest
        .came_after_last_sent
        .then_some(Linked::Newest { id: newest.id })
}

fn shortened(reply: &str, candidates: &[Candidate]) -> Vec<String> {
    let is_longer = |text: &str, most: usize| text.chars().nth(most).is_some();
    let messages = candidates
        .iter()
        .enumerate()
        .map(|(at, candidate)| (at, shown_of(at, candidates.len()), &candidate.body))
        .filter(|(_, most, body)| is_longer(body, *most))
        .map(|(at, most, _)| format!("message {} after {most} characters", key(at)));
    let reply = is_longer(reply, REPLY_CHARS)
        .then(|| format!("the reply before its last {REPLY_CHARS} characters"));
    messages.chain(reply).collect()
}

fn subject_of(reply: &Reply<'_>, candidates: &[Candidate]) -> DecisionSubject {
    let source = |candidate: &Candidate| SourceRef {
        kind: "message",
        id: candidate.id.to_string(),
        revision: None,
        happened_at: Some(candidate.queued_at),
        available_at: Some(candidate.queued_at),
    };
    DecisionSubject {
        message_uuid: reply.id,
        trace: Trace {
            known_until: Some(reply.written_at),
            sources: candidates.iter().map(source).collect(),
            cut: shortened(reply.body, candidates),
            feature_version: Some(features::VERSION.to_owned()),
            ..Trace::default()
        },
        ..DecisionSubject::default()
    }
}

fn rule_answer(candidates: &[Candidate]) -> ByRule {
    let newest = key(candidates.len().saturating_sub(1));
    let answer = Answer::Choice {
        choice: newest.clone(),
        probabilities: BTreeMap::from([(newest, 1.0)]),
        confidence: None,
    };
    ByRule {
        rule: NEWEST_SINCE_SENT,
        answers: BTreeMap::from([(WHICH.to_owned(), answer)]),
    }
}

pub async fn link(decider: &Decider, reply: &Reply<'_>, candidates: &[Candidate]) -> Linked {
    let mut facts = state(reply.body, candidates);
    facts[LEARNING] = json!({ WHICH: features::of_choice(reply, candidates) });
    let asking = questions(candidates);
    let subject = subject_of(reply, candidates);
    let by_rule = settled(candidates);
    let asked = match &by_rule {
        Some(_) => {
            let by = rule_answer(candidates);
            decider.settled_by_rule(QUESTION_SET, &facts, &asking, &subject, by)
        }
        None => {
            decider
                .ask(QUESTION_SET, facts, asking, subject, json!({}))
                .await
        }
    };
    let linked = by_rule.unwrap_or_else(|| compose(&asked, candidates));
    let (mark, score) = match &linked {
        Linked::Newest { .. } => ("chosen", 1.0),
        Linked::Message { probability, .. } => ("chosen", *probability),
        Linked::Nothing { probability } => ("none", *probability),
        Linked::Unanswered => ("none", 1.0),
    };
    let mark = if decider.applies() { mark } else { "none" };
    let effect = effect_of(&linked, &asked, reply, candidates);
    let composed = asked.composed(verdict_of(&linked, score));
    decider.mark_items(&asked, composed, mark, &[effect]).await;
    linked
}

fn effect_of(
    linked: &Linked,
    asked: &Asked,
    reply: &Reply<'_>,
    candidates: &[Candidate],
) -> ItemEffect {
    let (Linked::Newest { id } | Linked::Message { id, .. }) = linked else {
        let effective = matches!(linked, Linked::Nothing { .. }).then(|| json!(NONE));
        return ItemEffect {
            effective,
            ..ItemEffect::new(WHICH, CONSUMER, NOTHING_DONE)
        };
    };
    let linked_to = (0..candidates.len()).find(|at| candidates[*at].id == *id);
    let said = asked.choice(WHICH).map(|(said, _)| said);
    let replaced = linked_to.is_some_and(|at| said.is_some_and(|said| said != key(at)));
    ItemEffect {
        effective: linked_to.map(|at| json!(key(at))),
        overridden_by: replaced.then(|| NOT_THE_NEWEST.to_owned()),
        destination: reply
            .id
            .map(|message| format!("message:{message}/parent:{id}")),
        ..ItemEffect::new(WHICH, CONSUMER, "link")
    }
}

pub fn verdict_of(linked: &Linked, score: f64) -> Value {
    match linked {
        Linked::Message { id, .. } | Linked::Newest { id } => {
            json!({"score": score, "linked_message": id})
        }
        _ => json!({"score": score}),
    }
}

pub fn answer_of(linked: &Linked, applies: bool) -> LinkAnswer {
    match linked {
        Linked::Newest { id } if applies => LinkAnswer {
            in_reply_to: Some(*id),
            decided_by: "rule",
            probability: None,
        },
        Linked::Message { id, probability } if applies => LinkAnswer {
            in_reply_to: Some(*id),
            decided_by: "model",
            probability: Some(*probability),
        },
        Linked::Nothing { probability } if applies => LinkAnswer {
            in_reply_to: None,
            decided_by: "model",
            probability: Some(*probability),
        },
        _ => LinkAnswer {
            in_reply_to: None,
            decided_by: if applies { "unanswered" } else { "off" },
            probability: None,
        },
    }
}

pub async fn post_reply_link(
    State(state): State<BaseState>,
    Path(id): Path<Uuid>,
    Json(request): Json<LinkRequest>,
) -> Result<Json<LinkAnswer>, StatusCode> {
    let Some(decider) = state.decision_env().and_then(|env| env.decider(POINT)) else {
        return Ok(Json(answer_of(&Linked::Unanswered, false)));
    };
    let reply = Reply {
        id: None,
        body: &request.reply,
        written_at: chrono::Utc::now(),
    };
    let mail = candidates::mail_between(&state, id, request.sender).await?;
    let candidates = mail.answerable(&reply, Some(&request.candidates));
    if candidates.is_empty() {
        return Ok(Json(answer_of(&Linked::Unanswered, decider.applies())));
    }
    let linked = link(&decider, &reply, &candidates).await;
    Ok(Json(answer_of(&linked, decider.applies())))
}

pub async fn reply_target_on_send(
    state: &BaseState,
    (replier, recipient): (Uuid, Uuid),
    message: Uuid,
    body: &str,
) -> Option<Uuid> {
    let decider = state.decision_env()?.decider(POINT)?;
    let mail = candidates::mail_between(state, replier, recipient)
        .await
        .ok()?;
    let reply = Reply {
        id: Some(message),
        body,
        written_at: mail.sent_at(message).unwrap_or_else(chrono::Utc::now),
    };
    let candidates = mail.answerable(&reply, None);
    if candidates.is_empty() {
        return None;
    }
    let linked = link(&decider, &reply, &candidates).await;
    answer_of(&linked, decider.applies()).in_reply_to
}

#[cfg(test)]
mod fitted_tests;
#[cfg(test)]
mod tests;
