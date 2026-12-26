use crate::llm::decisions::point::Asked;
use crate::steerer::prod_point::about_this_call_only;

pub const FAILURES_BEFORE_STOP: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Answers,
    Unreadable,
    TooSlowOrRefused,
    Nothing,
}

impl Heard {
    pub fn cost_no_answer(self) -> bool {
        matches!(self, Self::TooSlowOrRefused | Self::Nothing)
    }

    pub fn is_the_calls_own_failure(self) -> bool {
        matches!(self, Self::Unreadable | Self::TooSlowOrRefused)
    }
}

pub fn heard(asked: &Asked) -> Heard {
    match &asked.error {
        None => Heard::Answers,
        Some(_) if asked.this_item_only => Heard::Unreadable,
        Some(_) if about_this_call_only(asked) => Heard::TooSlowOrRefused,
        Some(_) => Heard::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_tells_an_unreadable_reply_from_no_reply() {
        assert_eq!(heard(&Asked::default()), Heard::Answers);
        let silent = Asked::failed_with("connection refused");
        assert_eq!(heard(&silent), Heard::Nothing);
        let slow = Asked::failed_with(&crate::llm::LlmError::Timeout.to_string());
        assert_eq!(heard(&slow), Heard::TooSlowOrRefused);
        let unreadable = Asked {
            this_item_only: true,
            ..silent
        };
        assert_eq!(heard(&unreadable), Heard::Unreadable);
    }
}
