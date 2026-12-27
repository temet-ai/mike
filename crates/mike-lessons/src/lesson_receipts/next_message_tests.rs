use super::*;

const LESSON: &str = "Before you push, run `tool check --all`.";
const BAN: &str = "Never run `tool start --all`.";

fn answered(lesson: &str, next: &str) -> Answered {
    Answered {
        item_id: 1,
        item_text: lesson.to_owned(),
        prompt: "ship the tide table".to_owned(),
        next_turn_id: 8,
        next_message: next.to_owned(),
        available_at: DateTime::<Utc>::UNIX_EPOCH,
        went_against: true,
    }
}

fn said(answered: &Answered) -> Option<(bool, &'static str)> {
    let found = answered.said(&Vocabulary::default())?;
    assert_eq!(found.source_key, "turn:8");
    Some((found.corrects, found.source))
}

#[test]
fn the_operator_who_orders_the_lessons_own_command_corrects_the_work_on_it() {
    let again = Some((true, ORDERED_AGAIN));
    assert_eq!(
        said(&answered(LESSON, "No. Run `tool check --all`.")),
        again
    );
    assert_eq!(
        said(&answered(BAN, "Stop that. Never run `tool start --all`.")),
        again
    );
}

#[test]
fn a_message_that_only_mentions_the_command_or_orders_another_says_nothing() {
    for next in [
        "What does `tool check --all` print?",
        "Run `tool check --fast`.",
        "Never run `tool check --all`.",
        "That is wrong, look again.",
    ] {
        assert_eq!(said(&answered(LESSON, next)), None, "{next}");
    }
}

#[test]
fn an_order_for_the_next_step_or_one_that_was_there_from_the_start_is_no_correction() {
    let next = "Run `tool check --all`.";
    let next_step = Answered {
        went_against: false,
        ..answered(LESSON, next)
    };
    assert_eq!(said(&next_step), None);
    let told = Answered {
        prompt: "run `tool check --all` and push".to_owned(),
        ..answered(LESSON, next)
    };
    assert_eq!(said(&told), None);
}

#[test]
fn a_message_that_is_nothing_but_approval_holds_no_correction() {
    for next in ["yes", "OK, go ahead.", "Great! Ship it", "thanks\n"] {
        let weak = Some((false, ONLY_APPROVES));
        assert_eq!(said(&answered(LESSON, next)), weak, "{next}");
    }
}

#[test]
fn approval_with_anything_beside_it_and_silence_say_nothing() {
    for next in [
        "yes, but not on main",
        "do it right",
        "ok. now fix the header",
        "no",
        "yes. yes. yes. yes. yes.",
        "   ",
    ] {
        assert_eq!(said(&answered(LESSON, next)), None, "{next}");
    }
}
