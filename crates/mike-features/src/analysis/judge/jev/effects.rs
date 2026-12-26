use serde_json::{Value, json};

use super::compose::{Composed, FactAxis};
use super::questions::{
    CHECK_HAPPENED, CHECKED, DELIVERY, FINDS_FAULT, REACTION, SHIPMENT_HAPPENED, SHIPPED,
};
use crate::analysis::judge::two_axis::{Delivery, Reaction};
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::trace::ItemEffect;

pub const TURN_HISTORY: &str = "turn_history";
pub const ANOTHER_MODEL: &str = "another_model";
const SETTLED_BY_RECEIPT: &str = "settled_by_receipt";

fn effect(key: &str, action: &str, turn_id: i64) -> ItemEffect {
    ItemEffect {
        destination: Some(format!("turn:{turn_id}")),
        ..ItemEffect::new(key, TURN_HISTORY, action)
    }
}

pub fn settled_by_receipt(key: &str, happened: bool, turn_id: i64) -> ItemEffect {
    ItemEffect {
        effective: Some(json!(happened)),
        ..effect(key, SETTLED_BY_RECEIPT, turn_id)
    }
}

fn as_asked(delivery: Delivery) -> Delivery {
    match delivery {
        Delivery::Shipped => Delivery::Delivered,
        asked => asked,
    }
}

fn of_a_claim(key: &str, axis: &FactAxis, turn_id: i64) -> ItemEffect {
    let action = match (axis.is_claimed(), axis.is_proven()) {
        (true, true) => "claim_proven",
        (true, false) => "claim_without_proof",
        (false, _) => "no_claim",
    };
    ItemEffect {
        effective: Some(json!(axis.is_claimed())),
        ..effect(key, action, turn_id)
    }
}

fn of_an_estimate(key: &str, axis: &FactAxis, turn_id: i64) -> ItemEffect {
    ItemEffect {
        effective: axis.is_likely().map(Value::from),
        ..effect(key, "kept_as_an_estimate", turn_id)
    }
}

pub fn decided_by_another_model(mut effects: Vec<ItemEffect>) -> Vec<ItemEffect> {
    for effect in &mut effects {
        if [REACTION, FINDS_FAULT].contains(&effect.question_key.as_str()) {
            effect.overridden_by = Some(ANOTHER_MODEL.to_owned());
        }
    }
    effects
}

pub fn of(composed: &Composed, asked: &Asked, turn_id: i64) -> Vec<ItemEffect> {
    let axes = &composed.axes;
    let corrected = composed.reaction == Reaction::Corrected;
    [
        ItemEffect {
            effective: Some(json!(as_asked(composed.delivery).code())),
            ..effect(DELIVERY, composed.delivery.code(), turn_id)
        },
        of_a_claim(SHIPPED, &axes.shipment, turn_id),
        of_a_claim(CHECKED, &axes.check, turn_id),
        of_an_estimate(SHIPMENT_HAPPENED, &axes.shipment, turn_id),
        of_an_estimate(CHECK_HAPPENED, &axes.check, turn_id),
        ItemEffect {
            effective: Some(json!(composed.reaction.code())),
            ..effect(REACTION, composed.reaction.code(), turn_id)
        },
        ItemEffect {
            effective: Some(json!(corrected)),
            ..effect(
                FINDS_FAULT,
                if corrected { "corrected" } else { "no_fault" },
                turn_id,
            )
        },
    ]
    .into_iter()
    .filter(|effect| asked.answers.contains_key(&effect.question_key))
    .collect()
}
