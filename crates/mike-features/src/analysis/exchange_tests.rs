use super::{Exchange, Reply, reply_state, turns_around, turns_before};
use crate::wire::genuine::PromptAuthor;

fn replied(exchange: &Exchange, text: &str) -> serde_json::Value {
    reply_state(
        &exchange.turn(),
        &Reply {
            text,
            by: PromptAuthor::Person,
        },
    )
}

#[test]
fn reply_state_names_what_was_said_last_only_when_turns_came_between() {
    let mut exchange = Exchange {
        answer: Some("Fixed.".to_owned()),
        later_turn_id: Some(9),
        later_answer: Some("The build is green.".to_owned()),
        ..Exchange::default()
    };
    assert!(
        replied(&exchange, "still broken")
            .get("assistant_last_message")
            .is_none()
    );
    exchange.later_turns = 1;
    assert_eq!(
        replied(&exchange, "still broken")["assistant_last_message"],
        "The build is green."
    );
}

#[test]
fn authors_come_from_what_opened_the_turns() {
    let exchange = Exchange {
        asked_by: Some("launcher".to_owned()),
        message_by: Some("operator".to_owned()),
        ..Exchange::default()
    };
    assert_eq!(exchange.asker(), PromptAuthor::Launcher);
    assert_eq!(exchange.message_author(), Some(PromptAuthor::Person));
    let mail = Exchange {
        message_by: Some("machine".to_owned()),
        ..Exchange::default()
    };
    assert_eq!(mail.asker(), PromptAuthor::Person);
    assert_eq!(mail.message_author(), None);
}

fn between_other_turns(request: &str) -> Exchange {
    Exchange {
        turn_id: 5,
        message_turn_id: Some(8),
        request: request.to_owned(),
        answer: Some("Moved.".to_owned()),
        earlier_turn_id: Some(3),
        earlier_request: Some("rename the parser".to_owned()),
        before_turn_id: Some(4),
        answer_before: Some("Shall I also move the tests?".to_owned()),
        later_turns: 1,
        later_turn_id: Some(7),
        later_answer: Some("The build is green.".to_owned()),
        ..Exchange::default()
    }
}

#[test]
fn every_turn_whose_words_are_shown_is_named_and_no_other() {
    let short = between_other_turns("yes");
    assert_eq!(turns_before(&short.turn()), vec![3, 4]);
    assert_eq!(turns_around(&short.turn()), vec![3, 4, 7, 8]);

    let stands_alone = between_other_turns(&"word ".repeat(60));
    assert!(turns_before(&stands_alone.turn()).is_empty());
    assert_eq!(turns_around(&stands_alone.turn()), vec![7, 8]);

    let left_out = Exchange {
        earlier_request: None,
        later_answer: None,
        ..between_other_turns("yes")
    };
    assert_eq!(turns_around(&left_out.turn()), vec![4, 8]);
    let sent = replied(&left_out, "no");
    assert!(sent.get("earlier_request").is_none());
    assert!(sent.get("assistant_last_message").is_none());
}

#[test]
fn words_of_a_turn_nobody_can_name_are_not_shown() {
    let nameless = Exchange {
        earlier_turn_id: None,
        ..between_other_turns("yes")
    };
    let sent = replied(&nameless, "no");
    assert!(sent.get("earlier_request").is_none());
    assert_eq!(
        sent["answer_before_the_request"],
        "Shall I also move the tests?"
    );
}
