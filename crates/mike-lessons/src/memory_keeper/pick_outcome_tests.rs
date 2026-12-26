use super::*;

fn sent(resolution: &'static str, sent_a_card: bool) -> Supplied<'static> {
    Supplied {
        resolution,
        slug: Some("ui-polish"),
        sent_a_card,
    }
}

#[test]
fn a_card_that_went_out_names_the_place_its_receipt_is_looked_for() {
    let attempt = Uuid::from_u128(7);
    let effects = effects(sent("one", true), Some(attempt), true, Some(true));
    assert_eq!(effects[0].action, "card");
    assert_eq!(effects[0].destination, Some(destination(attempt)));
    assert_eq!(effects[0].effective, Some(json!("ui-polish")));
    assert_eq!(effects[1].question_key, ABOUT);
    assert_eq!(effects[1].effective, Some(json!(true)));
}

#[test]
fn a_card_the_session_already_holds_is_no_action_and_says_why() {
    let effects = effects(sent(SESSION_CURRENT, false), Some(Uuid::nil()), true, None);
    assert_eq!(effects[0].action, "none");
    assert_eq!(effects[0].overridden_by.as_deref(), Some(SESSION_CURRENT));
    assert_eq!(effects[0].destination, None);
    assert_eq!(effects[1].effective, None);
}

#[test]
fn a_shadow_answer_never_counts_as_the_card_that_was_sent() {
    let effects = effects(sent("one", true), Some(Uuid::nil()), false, Some(false));
    assert_eq!(effects[0].action, "none");
    assert_eq!(effects[0].overridden_by.as_deref(), Some("shadow"));
}
