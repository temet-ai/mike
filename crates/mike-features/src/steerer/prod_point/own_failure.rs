use crate::llm::LlmError;
use crate::llm::decisions::point::Asked;

const THIS_CALL_REFUSED: [u16; 3] = [400, 413, 422];

pub fn about_this_call_only(asked: &Asked) -> bool {
    let told = |error: LlmError| asked.error.as_deref() == Some(error.to_string().as_str());
    asked.this_item_only
        || told(LlmError::Timeout)
        || THIS_CALL_REFUSED
            .into_iter()
            .any(|status| told(LlmError::Http { status }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_this_call_only_covers_a_slow_or_refused_call_and_no_outage() {
        let failed =
            |error: LlmError| about_this_call_only(&Asked::failed_with(&error.to_string()));
        assert!(failed(LlmError::Timeout));
        for status in THIS_CALL_REFUSED {
            assert!(failed(LlmError::Http { status }), "{status}");
        }
        assert!(!failed(LlmError::Http { status: 500 }));
        assert!(!failed(LlmError::Transport(
            "connection refused".to_owned()
        )));
        assert!(!about_this_call_only(&Asked::default()));
    }
}
