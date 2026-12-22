use super::{CLOSE, FinishCheck, LEAD, asks};

fn opening(list: &str) -> String {
    format!(
        "<system-reminder>\nStop hook feedback:\n[stop]: {LEAD}\n\n{list}\n\n{CLOSE} Say what was missing.\n</system-reminder>"
    )
}

fn read(answer: &str) -> Option<FinishCheck> {
    FinishCheck::of_turn(&opening("1. Rename the export button"), Some(answer))
}

#[test]
fn of_turn_when_the_first_line_says_nothing_is_missing_reads_nothing() {
    for first_line in [
        "Nothing was missing.",
        "I went through all three: nothing is missing.",
        "**Nothing's missing**",
        "Checked again, NOTHING MISSING",
    ] {
        assert_eq!(
            read(&format!("\n\n{first_line}\n\n1. Renamed.")),
            Some(FinishCheck::Nothing),
            "{first_line}"
        );
    }
}

#[test]
fn of_turn_when_a_later_line_says_nothing_is_missing_reads_found() {
    let answer =
        "The second ask was not done: the label still said Save.\n\nNow nothing is missing.";
    assert_eq!(read(answer), Some(FinishCheck::Found));
}

#[test]
fn of_turn_without_an_answer_reads_no_result() {
    let opening = opening("1. Rename the export button");
    assert_eq!(FinishCheck::of_turn(&opening, None), None);
    assert_eq!(FinishCheck::of_turn(&opening, Some(" \n ")), None);
}

#[test]
fn of_turn_that_opened_with_another_message_reads_no_result() {
    let answer = Some("The tests were missing.");
    assert_eq!(FinishCheck::of_turn("Rename the button", answer), None);
}

#[test]
fn of_turn_whose_message_only_quotes_the_lead_sentence_reads_no_result() {
    let quoting = format!("Count the messages with \"{LEAD}\", then report.");
    assert_eq!(
        FinishCheck::of_turn(&quoting, Some("There were four.")),
        None
    );
}

#[test]
fn of_turn_typed_over_by_the_operator_still_reads_the_check() {
    let typed = format!("{}\n\nalso bump the version", opening("1. Rename it"));
    assert_eq!(
        FinishCheck::of_turn(&typed, Some("The changelog line was missing.")),
        Some(FinishCheck::Found)
    );
}

#[test]
fn asks_of_a_check_returns_the_list_word_for_word() {
    let list = "1. Rename the export button\n   and keep the icon\n\n2. Update the guide\n\nAsked earlier in this session, shortened:\n- Add an export";
    assert_eq!(asks(&opening(list)), Some(list));
}

#[test]
fn asks_that_quote_the_closing_sentence_are_kept_whole() {
    let list = format!("1. End the note with \"{CLOSE}\"\n2. Send it");
    assert_eq!(asks(&opening(&list)), Some(list.as_str()));
}

#[test]
fn asks_without_the_closing_sentence_returns_the_rest_of_the_message() {
    assert_eq!(
        asks(&format!("{LEAD}\n1. Send the note\n")),
        Some("1. Send the note")
    );
}
