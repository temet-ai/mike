use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use super::writer::{self, Work};
use crate::store::persistence::PersistHandle;

pub const NOTHING_DONE: &str = "none";

#[derive(Debug, Clone, PartialEq)]
pub struct ItemEffect {
    pub question_key: String,
    pub consumer: &'static str,
    pub action: String,
    pub effective: Option<Value>,
    pub overridden_by: Option<String>,
    pub chance: Option<f64>,
    pub position: Option<i32>,
    pub destination: Option<String>,
}

impl ItemEffect {
    pub fn new(
        question_key: impl Into<String>,
        consumer: &'static str,
        action: impl Into<String>,
    ) -> Self {
        Self {
            question_key: question_key.into(),
            consumer,
            action: action.into(),
            effective: None,
            overridden_by: None,
            chance: None,
            position: None,
            destination: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectRow {
    attempt_id: Uuid,
    question_key: Option<String>,
    consumer: String,
    action: String,
    effective: Option<Value>,
    overridden_by: Option<String>,
    chance: Option<f64>,
    position: Option<i32>,
    destination: String,
    status: &'static str,
    decided_at: DateTime<Utc>,
}

fn status_of(action: &str) -> &'static str {
    if action == NOTHING_DONE {
        "no_action"
    } else {
        "intended"
    }
}

fn verdict_of(composed: &Value) -> Value {
    composed.get("verdict").unwrap_or(composed).clone()
}

fn of_items(attempt_id: Uuid, effects: &[ItemEffect], at: DateTime<Utc>) -> Vec<EffectRow> {
    effects
        .iter()
        .map(|effect| EffectRow {
            attempt_id,
            question_key: Some(effect.question_key.clone()),
            consumer: effect.consumer.to_owned(),
            action: effect.action.clone(),
            effective: effect.effective.clone(),
            overridden_by: effect.overridden_by.clone(),
            chance: effect.chance,
            position: effect.position,
            destination: effect.destination.clone().unwrap_or_default(),
            status: status_of(&effect.action),
            decided_at: at,
        })
        .collect()
}

pub fn rows_at(
    attempt_id: Uuid,
    point: &str,
    (composed, applied): (&Value, &str),
    at: DateTime<Utc>,
) -> Vec<EffectRow> {
    let verdict = verdict_of(composed);
    let lessons = if point == "lesson_supply" && applied != NOTHING_DONE {
        lessons(&verdict)
    } else {
        Vec::new()
    };
    if !lessons.is_empty() {
        return of_items(attempt_id, &lessons, at);
    }
    vec![EffectRow {
        attempt_id,
        question_key: None,
        consumer: point.to_owned(),
        action: applied.to_owned(),
        effective: Some(verdict),
        overridden_by: None,
        chance: None,
        position: None,
        destination: String::new(),
        status: status_of(applied),
        decided_at: at,
    }]
}

fn lessons(verdict: &Value) -> Vec<ItemEffect> {
    const CONSUMER: &str = "lesson_supply";
    let ids = |list: &str| -> Vec<i64> {
        verdict[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_i64().or_else(|| id.as_str()?.parse().ok()))
            .collect()
    };
    let let_through = ids("let_through");
    let drawn_at = verdict["let_through_chance"].as_f64().filter(|c| *c > 0.0);
    let mut effects = Vec::new();
    for (list, action) in [
        ("keep", "sent"),
        ("hold", "held"),
        ("not_yet", "not_yet"),
        ("no_answer", "no_answer"),
    ] {
        for id in ids(list) {
            let drawn = list == "hold" && let_through.contains(&id);
            let mut effect = ItemEffect::new(
                format!("lesson_{id}"),
                CONSUMER,
                if drawn { "sent" } else { action },
            );
            if drawn {
                effect.chance = drawn_at;
                effect.overridden_by = Some("let_through".to_owned());
            }
            effects.push(effect);
        }
    }
    effects
}

pub fn rows(
    attempt_id: Uuid,
    point: &str,
    done: (&Value, &str),
    effects: &[ItemEffect],
) -> Vec<EffectRow> {
    let at = Utc::now();
    if effects.is_empty() {
        rows_at(attempt_id, point, done, at)
    } else {
        of_items(attempt_id, effects, at)
    }
}

pub fn apply(persist: &PersistHandle, point: &'static str, rows: Vec<EffectRow>) {
    if !rows.is_empty() {
        writer::put(persist, Work::Effects { point, rows });
    }
}
