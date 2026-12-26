use super::{NextMessageState, TextState, assistant_state, next_message_state, prompt_state};

#[test]
fn a_turn_shows_its_final_answer_or_that_there_is_none() {
    let present = assistant_state(Some("done"), None);
    assert_eq!(present, TextState::Present);
    let silent = assistant_state(None, Some("said_nothing"));
    assert_eq!(silent, TextState::EmptyTurn);
    for missing in ["still_working", "cut_off", "no_request"] {
        assert_eq!(assistant_state(None, Some(missing)), TextState::Missing);
    }
}

#[test]
fn a_blank_prompt_is_missing_not_empty() {
    assert_eq!(prompt_state(None), TextState::Missing);
    assert_eq!(prompt_state(Some(" ")), TextState::Missing);
    assert_eq!(prompt_state(Some("fix it")), TextState::Present);
}

#[test]
fn next_message_states_follow_the_turn_facts() {
    assert_eq!(
        next_message_state(true, Some("resolved"), Some("thanks")),
        NextMessageState::Present
    );
    assert_eq!(
        next_message_state(true, Some("resolved"), None),
        NextMessageState::Missing
    );
    assert_eq!(
        next_message_state(true, Some("none_session_settled"), None),
        NextMessageState::None
    );
    assert_eq!(
        next_message_state(true, Some("pending"), None),
        NextMessageState::Pending
    );
    assert_eq!(
        next_message_state(false, None, None),
        NextMessageState::Unknown
    );
}
