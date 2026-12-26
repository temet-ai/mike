use serde_json::{Value, json};

use crate::llm::decisions::local_answers::WaitingTurn;

const SYSTEM: &str = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no.";

pub const QUESTION: &str = "Does operator_next_message say or imply the assistant got something wrong in the turn: a mistake, a misread ask, an unchecked claim, an ignored instruction, or work not done? Re-asking for the same thing counts.
yes: The next message corrects, challenges or re-asks for something the turn got wrong.
no: The next message does not fault the turn.";

const TOP_TOKENS: u8 = 20;

fn state(turn: &WaitingTurn) -> String {
    format!(
        "{{\"operator_request\": {}, \"assistant_turn_end\": {}, \"operator_next_message\": {}}}",
        json!(turn.operator_request),
        json!(turn.assistant_turn_end),
        json!(turn.operator_next_message),
    )
}

fn user(turn: &WaitingTurn) -> String {
    format!(
        "State:\n{}\n\nQuestion: {QUESTION}\n\nAnswer yes or no.",
        state(turn)
    )
}

pub fn request(turn: &WaitingTurn, model: &str) -> Value {
    json!({
        "model": model,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": user(turn)},
        ],
        "temperature": 0,
        "max_tokens": 1,
        "logprobs": true,
        "top_logprobs": TOP_TOKENS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_carries_the_text_the_model_was_tuned_on() -> anyhow::Result<()> {
        let fixture: Value = serde_json::from_str(include_str!("prompt_fixture.json"))?;
        let given = |key: &str| {
            fixture["state"][key]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| anyhow::anyhow!("the fixture has no {key}"))
        };
        let turn = WaitingTurn {
            record_id: 1,
            operator_request: given("operator_request")?,
            assistant_turn_end: given("assistant_turn_end")?,
            operator_next_message: given("operator_next_message")?,
        };

        assert_eq!(
            request(&turn, "small-1"),
            json!({
                "model": "small-1",
                "messages": [
                    {"role": "system", "content": fixture["system"]},
                    {"role": "user", "content": fixture["user"]},
                ],
                "temperature": 0,
                "max_tokens": 1,
                "logprobs": true,
                "top_logprobs": 20,
            })
        );
        Ok(())
    }
}
