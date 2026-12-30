mod pointer;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::HISTORY;
use super::live::{Asked, LiveAnswers};
use super::natural::SOURCE_VERSION;
use crate::analysis::exchange::{Exchange, turns_before};
use crate::llm::decisions::learning::{NewExample, digest_of, features_of, made_from, origin_read};
use crate::llm::decisions::operator_text::typed_by_operator;
use crate::llm::decisions::trace::keys::message_key;
use crate::llm::decisions::trace::{Observation, Seen};
use crate::steerer::correction_classifier::POINT;
use crate::steerer::correction_classifier::link::{self, ANSWERS_TURN, LINK_SET};
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::reply_links::ToAsk;
use crate::store::persistence::{PersistError, PersistHandle};
use pointer::{By, Pointer, Shown, points_at};

pub const SOURCE: &str = "message_points_at_one_v1";
const SENT_AROUND_FROM: i64 = 3;
const MESSAGE_OF_ITEM: &str = "SELECT i.item_key FROM decisions.items i
  JOIN decisions.opportunities o ON o.id = i.opportunity_id
 WHERE i.id = $1 AND o.point = $2 AND i.axis = $3";

#[derive(Debug, sqlx::FromRow)]
struct Message {
    #[sqlx(flatten)]
    asked: ToAsk,
    message_turn_id: i64,
    said_at: DateTime<Utc>,
    group_key: String,
}

type Exchanges = HashMap<i64, Exchange>;

impl Message {
    fn id(&self) -> i64 {
        self.asked.link.message_id
    }

    fn both<'a>(&self, exchanges: &'a Exchanges) -> Option<[&'a Exchange; 2]> {
        let link = &self.asked.link;
        let of = |turn: Option<i64>| turn.and_then(|turn| exchanges.get(&turn));
        Some([of(link.later_turn_id)?, of(link.earlier_turn_id)?])
    }

    fn question(&self, exchanges: &Exchanges) -> Value {
        json!({
            "state": link::state(&self.asked, exchanges),
            "questions": link::questions(),
            "question_key": ANSWERS_TURN,
        })
    }

    fn origins(&self, both: [&Exchange; 2]) -> Vec<Value> {
        let own = origin_read("turn", self.message_turn_id, &self.asked.text);
        let mut origins = vec![own];
        origins.extend(both.into_iter().flat_map(origins_of));
        origins
    }
}

fn shown(exchange: &Exchange) -> Shown<'_> {
    Shown {
        request: &exchange.request,
        answer: exchange.closing().final_answer().unwrap_or_default(),
    }
}

fn origins_of(exchange: &Exchange) -> Vec<Value> {
    let answer = exchange.answer.as_deref().unwrap_or_default();
    let before = turns_before(&exchange.turn());
    let beside = [
        ("turn", exchange.earlier_turn_id, &exchange.earlier_request),
        (
            "turn_answer",
            exchange.before_turn_id,
            &exchange.answer_before,
        ),
    ];
    let beside = beside.into_iter().filter_map(|(kind, turn, text)| {
        let turn = turn.filter(|turn| before.contains(turn))?;
        Some(origin_read(kind, turn, text.as_deref()?))
    });
    [
        origin_read("turn", exchange.turn_id, &exchange.request),
        origin_read("turn_answer", exchange.turn_id, answer),
    ]
    .into_iter()
    .chain(beside)
    .collect()
}

#[derive(Debug, Default)]
pub struct Pointed {
    pub examples: Vec<NewExample>,
    pub observations: Vec<Observation>,
}

impl Pointed {
    fn take(&mut self, message: &Message, exchanges: &Exchanges, live: &LiveAnswers) {
        let Some(item_key) = message_key(Some(message.id()), None, None) else {
            return;
        };
        let (Some(both), Some(typed)) = (
            message.both(exchanges),
            typed_by_operator(&message.asked.text),
        ) else {
            return;
        };
        let [later, earlier] = both.map(shown);
        let Some(pointer) = points_at(&typed, later, earlier) else {
            return;
        };
        let answered = live.to(Asked {
            point: POINT,
            variant: LINK_SET,
            axis: ANSWERS_TURN,
            item_key: &item_key,
        });
        let answered = answered.filter(|_| pointer.by == By::Name);
        let decided_at = answered.map_or(message.said_at, |live| live.asked_at);
        let asked = message.question(exchanges);
        let digest = digest_of(&asked["state"], &asked["questions"]);
        self.observations
            .push(observation(message, &item_key, pointer));
        self.examples.push(NewExample {
            point: POINT.to_owned(),
            variant: LINK_SET.to_owned(),
            axis: ANSWERS_TURN.to_owned(),
            item_key,
            group_key: message.group_key.clone(),
            session_id: Some(message.asked.link.session_id),
            decided_at,
            available_at: message.said_at.max(decided_at),
            features: features_of(ANSWERS_TURN, &asked["state"]),
            target: pointer.at.to_owned(),
            incumbent: answered.map(|live| live.answer.clone()),
            ask: Some(made_from(
                json!({ "digest": digest }),
                message.origins(both),
            )),
            writer: "code".to_owned(),
            source: SOURCE.to_owned(),
            source_version: SOURCE_VERSION,
            source_key: key_of(message.id()),
        });
    }
}

fn observation(message: &Message, item_key: &str, pointer: Pointer) -> Observation {
    Observation {
        point: POINT.to_owned(),
        axis: ANSWERS_TURN.to_owned(),
        item_key: item_key.to_owned(),
        state: Seen::Settled,
        value: Some(pointer.at.to_owned()),
        writer: "code",
        source: SOURCE,
        source_version: SOURCE_VERSION,
        source_key: key_of(message.id()),
        assisted: false,
        partial: true,
        observed_at: message.said_at,
        available_at: message.said_at,
        detail: json!({ "by_a_quote": pointer.by == By::Quote }),
        withdrawn: false,
    }
}

fn key_of(message: i64) -> String {
    format!("message:{message}")
}

async fn messages(persist: &PersistHandle, ids: &[i64]) -> Result<Vec<Message>, PersistError> {
    crate::metrics::time_db("pointing_messages", async move {
        Ok(sqlx::query_as(include_str!("messages.sql"))
            .bind(ids)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

async fn exchanges_of(
    persist: &PersistHandle,
    messages: &[Message],
) -> Result<Exchanges, PersistError> {
    let mut turns: Vec<(i64, Option<i64>)> = messages
        .iter()
        .flat_map(|one| [one.asked.link.later_turn_id, one.asked.link.earlier_turn_id])
        .flatten()
        .map(|turn| (turn, None))
        .collect();
    turns.sort_unstable();
    turns.dedup();
    persist.dossier().exchanges(&turns).await
}

pub async fn pointed(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<Pointed, PersistError> {
    let ids: Vec<i64> = crate::metrics::time_db("pointing_message_ids", async move {
        Ok::<_, PersistError>(
            sqlx::query_scalar(include_str!("pointing.sql"))
                .bind(since)
                .bind((now - HISTORY).min(since))
                .bind(SENT_AROUND_FROM)
                .fetch_all(persist.pool())
                .await?,
        )
    })
    .await?;
    let messages = messages(persist, &ids).await?;
    let exchanges = exchanges_of(persist, &messages).await?;
    let sessions = messages.iter().map(|one| one.asked.link.session_id);
    let live = LiveAnswers::to_messages(persist, sessions.collect(), &ids).await?;
    let mut pointed = Pointed::default();
    for message in &messages {
        pointed.take(message, &exchanges, &live);
    }
    Ok(pointed)
}

async fn asked_about(persist: &PersistHandle, id: i64) -> Result<Option<Value>, PersistError> {
    let messages = messages(persist, &[id]).await?;
    let exchanges = exchanges_of(persist, &messages).await?;
    Ok(messages.first().map(|one| one.question(&exchanges)))
}

fn number(key: &str, kind: &str) -> Option<i64> {
    key.strip_prefix(kind)?.parse().ok()
}

pub async fn asked_again(
    persist: &PersistHandle,
    source_key: &str,
) -> Result<Option<Value>, PersistError> {
    match number(source_key, "message:") {
        Some(id) => asked_about(persist, id).await,
        None => Ok(None),
    }
}

pub async fn asked_of_item(
    persist: &PersistHandle,
    source_key: &str,
) -> Result<Option<Value>, PersistError> {
    let Some(item) = number(source_key, "item:") else {
        return Ok(None);
    };
    let about: Option<String> = crate::metrics::time_db("message_of_item", async {
        sqlx::query_scalar(MESSAGE_OF_ITEM)
            .bind(item)
            .bind(POINT)
            .bind(ANSWERS_TURN)
            .fetch_optional(persist.pool())
            .await
    })
    .await?;
    match about.and_then(|key| number(&key, "request:")) {
        Some(id) => asked_about(persist, id).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
