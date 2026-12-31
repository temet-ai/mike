use std::hint::black_box;
use std::sync::LazyLock;

use serde_json::json;

use super::known::Reader;
use crate::llm::decisions::{DecisionRequest, NoulCriteria, Question};

const POINT: &str = "turn_judge";

static MADE_UP: LazyLock<DecisionRequest> = LazyLock::new(|| {
    let yes_or_no = |instructions: &str| Question::Noul {
        instructions: instructions.to_owned(),
        criteria: NoulCriteria {
            yes: "It is.".to_owned(),
            no: "It is not.".to_owned(),
        },
    };
    let which = Question::Choice {
        instructions: "Which of `threads` is it about?".to_owned(),
        criteria: [("first", "The first."), ("none", "None of them.")]
            .map(|(key, means)| (key.to_owned(), means.to_owned()))
            .into(),
    };
    let words = "It changed the file, ran 12 tests and pushed the branch. ";
    DecisionRequest {
        model: String::new(),
        state: json!({
            "ask": "Please repair the page and say when it is live.",
            "at": "2026-12-31T14:55:11.123456Z",
            "said": words.repeat(60),
            "session": "00000000-1111-4222-8333-444444444444",
            "threads": [{"slug": "first", "tldr": words}, {"slug": "second", "tldr": words}],
            "tools": (0..12).map(|n| json!({"name": "Bash", "ok": n % 3 != 0})).collect::<Vec<_>>(),
        }),
        questions: [
            ("backed_by_a_check", yes_or_no("Did a check back it?")),
            ("threads_0", yes_or_no("Is it `threads[0]`?")),
            ("threads_1", yes_or_no("Is it `threads[1]`?")),
            ("which", which),
        ]
        .map(|(key, question)| (key.to_owned(), question))
        .into(),
    }
});

pub(super) fn rehearse(reader: &Reader) -> usize {
    let body = super::sent(&reader.pages(POINT, &MADE_UP));
    black_box(&body).len()
}
