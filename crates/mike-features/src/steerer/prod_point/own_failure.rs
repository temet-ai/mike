use crate::llm::LlmError;
use crate::llm::decisions::point::Asked;

pub fn about_this_call_only(asked: &Asked) -> bool {
    asked.this_item_only || asked.error.as_deref() == Some(LlmError::Timeout.to_string().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_this_call_only_covers_a_slow_call_and_no_outage() {
        let failed =
            |error: LlmError| about_this_call_only(&Asked::failed_with(&error.to_string()));
        assert!(failed(LlmError::Timeout));
        assert!(!failed(LlmError::Http { status: 500 }));
        assert!(!failed(LlmError::Transport(
            "connection refused".to_owned()
        )));
        assert!(!about_this_call_only(&Asked::default()));
    }
}
