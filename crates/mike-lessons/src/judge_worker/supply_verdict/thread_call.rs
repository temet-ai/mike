use crate::store::persistence::supplied_items::{PendingVerdict, SavedJudgment};

const DECIDED_BY: &str = "card_thread_call";

pub(super) fn judgment(item: &PendingVerdict) -> Option<SavedJudgment> {
    let call = item.thread_call.as_ref()?;
    Some(SavedJudgment {
        verdict: "used".to_owned(),
        rationale: "After it got the card, the session called the card's own thread.".to_owned(),
        evidence: format!("{} {}", call.tool_name, call.slug),
        model: DECIDED_BY.to_owned(),
        question_set: None,
    })
}
