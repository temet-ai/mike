use serde_json::{Value, json};

use crate::analysis::exchange::{Exchange, Reply, reply_state};
use crate::wire::genuine::PromptAuthor;

pub fn state(typed: &str, exchange: &Exchange) -> Value {
    reply_state(
        &exchange.turn(),
        &Reply {
            text: typed,
            by: PromptAuthor::Person,
        },
    )
}

pub fn interjection_state(typed: &str, exchange: &Exchange, stage: &str) -> Value {
    let mut asked = state(typed, exchange);
    asked["stage"] = json!(stage);
    asked
}
