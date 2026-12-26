use crate::llm::decisions::point::Asked;

pub const FAILURES_BEFORE_STOP: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Answers,
    Unreadable,
    Nothing,
}

pub fn heard(asked: &Asked) -> Heard {
    match &asked.error {
        None => Heard::Answers,
        Some(_) if asked.this_item_only => Heard::Unreadable,
        Some(_) => Heard::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_tells_an_unreadable_reply_from_no_reply() {
        assert_eq!(heard(&Asked::default()), Heard::Answers);
        let silent = Asked::failed_with("timeout");
        assert_eq!(heard(&silent), Heard::Nothing);
        let unreadable = Asked {
            this_item_only: true,
            ..silent
        };
        assert_eq!(heard(&unreadable), Heard::Unreadable);
    }
}
