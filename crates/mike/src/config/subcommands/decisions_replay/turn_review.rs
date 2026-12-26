use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::jev::Source;
use super::labelled::{self, Labelled};
use super::point::{Judged, Prepared, ReplayPoint};
use super::turn_judge::{ReadyTurn, ready_turns};
use crate::analysis::judge::jev::questions::FINDS_FAULT;
use crate::analysis::judge::jev::{self, POINT, QUESTION_SET, Shape};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::llm::decisions::point::Asked;
use crate::store::persistence::PersistHandle;

const AXES: [&str; 3] = ["reaction", "delivery", "label"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Gold {
    pub reaction: Option<String>,
    pub delivery: Option<String>,
    pub label: Option<String>,
}

pub(super) struct Ready {
    pub record: Labelled,
    pub turn: ReadyTurn,
    pub gold: Gold,
}

pub(super) struct TurnReview;

fn axis<'a>(value: Option<&'a Value>, name: &str) -> Option<&'a str> {
    value?.get(name)?.as_str()
}

fn gold(record: &Labelled) -> Option<Gold> {
    let verdict = record.composed.as_ref()?.get("verdict");
    if record.right() {
        return Some(Gold {
            reaction: axis(verdict, "reaction").map(str::to_owned),
            delivery: axis(verdict, "delivery").map(str::to_owned),
            label: None,
        });
    }
    let expected = record.evidence.get("expected")?;
    let named = |name: &str| axis(Some(expected), name).map(str::to_owned);
    if AXES.iter().all(|a| expected.get(*a).is_none()) {
        return None;
    }
    let label = named("label");
    let keep_old = |name: &str| {
        named(name).or_else(|| {
            label
                .is_none()
                .then(|| axis(verdict, name).map(str::to_owned))
                .flatten()
        })
    };
    Some(Gold {
        reaction: keep_old("reaction"),
        delivery: keep_old("delivery"),
        label: label.clone(),
    })
}

type Axes = (Option<Reaction>, Option<Delivery>);

fn answered_axes(item: &Ready, asked: &Asked) -> Option<Axes> {
    match item.turn.shape() {
        Shape::TwoAxis { has_next: true } => {
            let shipped = item.turn.evidence.receipts.shipped.known();
            Some(jev::axes_answered(asked, shipped == Some(true)))
        }
        _ => {
            let composed = item.turn.composed_stop(asked)?;
            Some((Some(composed.reaction), Some(composed.delivery)))
        }
    }
}

fn matches(gold: &Gold, (reaction, delivery): Axes) -> Option<bool> {
    let same = |gold: Option<&str>, said: Option<&str>| Some(gold? == said?);
    [
        same(gold.reaction.as_deref(), reaction.map(Reaction::code)),
        same(gold.delivery.as_deref(), delivery.map(Delivery::code)),
    ]
    .into_iter()
    .flatten()
    .reduce(|a, b| a && b)
}

pub(super) async fn load(
    persist: &PersistHandle,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<(Vec<Ready>, usize)> {
    let records = labelled::load(persist, POINT, since, limit).await?;
    let total = records.len();
    let ids: Vec<i64> = records.iter().filter_map(|r| r.operator_turn_id).collect();
    let mut turns = ready_turns(persist, &ids).await?;
    let out: Vec<Ready> = records
        .into_iter()
        .filter_map(|record| {
            let gold = gold(&record)?;
            let turn = turns.remove(&record.operator_turn_id?)?;
            Some(Ready { record, turn, gold })
        })
        .collect();
    let skipped = total - out.len();
    Ok((out, skipped))
}

impl ReplayPoint for TurnReview {
    type Item = Ready;
    const POINT: &'static str = POINT;
    const QUESTION_SET: &'static str = QUESTION_SET;
    const OUTCOME_SOURCE: &'static str = labelled::SOURCE;

    fn source(item: &Ready) -> Source {
        Source::Record(item.record.record_id)
    }

    fn item_id(item: &Ready) -> String {
        item.record.record_id.to_string()
    }

    fn item_at(item: &Ready) -> DateTime<Utc> {
        item.record.created_at
    }

    fn label(item: &Ready) -> String {
        format!("{} expected={:?}", item.record.label, item.gold)
    }

    fn prepare(item: &Ready) -> Prepared {
        item.turn.reply()
    }

    fn compose(item: &Ready, asked: &Asked) -> Option<Judged> {
        let axes = answered_axes(item, asked)?;
        let right = matches(&item.gold, axes)?;
        Some(Judged {
            composed: json!({
                "reaction": axes.0.map(Reaction::code),
                "delivery": axes.1.map(Delivery::code),
                "expected": format!("{:?}", item.gold),
            }),
            score: asked.noul(FINDS_FAULT).unwrap_or_default(),
            positive: Some(right),
            decision_right: Some(right),
            agrees_current: Some(item.record.right() == right),
        })
    }

    fn question_positive(_: &Ready, _: &str) -> Option<bool> {
        None
    }

    fn current_positive(_: &Ready, _: &str) -> Option<bool> {
        None
    }
}
