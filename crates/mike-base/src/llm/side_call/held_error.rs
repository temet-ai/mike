use super::LlmError;

pub(super) fn most_telling(held: Option<LlmError>, next: LlmError) -> LlmError {
    let Some(held) = held else {
        return next;
    };
    match (held.refusal(), next.refusal()) {
        (None, Some(_)) => held,
        (Some(first), Some(second)) if first.wait_secs() < second.wait_secs() => held,
        _ => next,
    }
}
