use serde_json::Value;

use crate::wire::machine_text::is_compaction_request;

const AWAY_RECAP_PREFIX: &str = "The user stepped away and is coming back. Recap in under 40 words";
const COMPACTION_PREFIX: &str = "CRITICAL: Respond with TEXT ONLY.";

fn asks_for_a_recap_or_summary(text: &str) -> bool {
    text.starts_with(AWAY_RECAP_PREFIX)
        || (text.trim_start().starts_with(COMPACTION_PREFIX) && is_compaction_request(text))
}

pub fn is_recap_or_compaction_call(body_bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body_bytes) else {
        return false;
    };
    let Some(last_user) = value
        .get("messages")
        .and_then(Value::as_array)
        .and_then(|messages| {
            messages
                .iter()
                .rev()
                .find(|m| m.get("role").and_then(Value::as_str) == Some("user"))
        })
    else {
        return false;
    };
    match last_user.get("content") {
        Some(Value::String(text)) => asks_for_a_recap_or_summary(text),
        Some(Value::Array(blocks)) => blocks.iter().any(|block| {
            block
                .get("text")
                .and_then(Value::as_str)
                .is_some_and(asks_for_a_recap_or_summary)
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn body(content: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"messages": [{"role": "user", "content": content}]}))
            .unwrap_or_default()
    }

    #[test]
    fn recap_string_content_is_recognised() {
        let text = format!("{AWAY_RECAP_PREFIX}: what happened?");
        assert!(is_recap_or_compaction_call(&body(json!(text))));
    }

    #[test]
    fn recap_block_content_is_recognised() {
        let text = format!("{AWAY_RECAP_PREFIX}: what happened?");
        assert!(is_recap_or_compaction_call(&body(
            json!([{"type": "text", "text": text}])
        )));
    }

    #[test]
    fn compaction_is_recognised_whatever_the_person_typed_after_the_command() {
        let request = "CRITICAL: Respond with TEXT ONLY. Do NOT call any tools.\n\nYour task is to create a detailed summary of the conversation so far.\n\nAdditional Instructions:\nkeep what came after Stop hook feedback:";
        assert!(is_recap_or_compaction_call(&body(json!([
            {"type": "text", "text": "question two"},
            {"type": "text", "text": request}
        ]))));
    }

    #[test]
    fn compaction_of_a_part_of_the_conversation_is_recognised() {
        for part in [
            "this conversation. This summary will be placed at the start of a continuing session",
            "the RECENT portion of the conversation",
        ] {
            let request = format!(
                "CRITICAL: Respond with TEXT ONLY. Do NOT call any tools.\n\nYour task is to create a detailed summary of {part}"
            );
            assert!(is_recap_or_compaction_call(&body(json!(request))), "{part}");
        }
    }

    #[test]
    fn message_that_quotes_a_compaction_request_is_an_ordinary_prompt() {
        assert!(!is_recap_or_compaction_call(&body(json!(
            "why does it say \"CRITICAL: Respond with TEXT ONLY. Do NOT call any tools.\" and \"Your task is to create a detailed summary of the conversation so far\"?"
        ))));
    }

    #[test]
    fn ordinary_prompt_is_neither_a_recap_nor_a_compaction() {
        assert!(!is_recap_or_compaction_call(&body(json!("fix the bug"))));
        assert!(!is_recap_or_compaction_call(&body(json!(
            "give me a detailed summary of the conversation with the vendor"
        ))));
        assert!(!is_recap_or_compaction_call(b"not json"));
    }
}
