use super::{By, Pointer, Shown, points_at};
use crate::store::persistence::reply_links::{EARLIER, LATER};

const LATER_ANSWER: &str =
    "I opened #214 for the parser.\nThe parser now splits on spaces and keeps its tests.";
const EARLIER_ANSWER: &str =
    "Moved in 5d6e7f8, see /pull/198.\nThe settings page shows every toggle with its default.";

fn said(message: &str) -> Option<Pointer> {
    let shown = |answer| Shown {
        request: "do #77 next",
        answer,
    };
    points_at(message, shown(LATER_ANSWER), shown(EARLIER_ANSWER))
}

fn at(at: &'static str, by: By) -> Option<Pointer> {
    Some(Pointer { at, by })
}

#[test]
fn a_whole_line_of_one_answer_points_at_that_exchange() {
    let earlier = "> The settings page shows every toggle with its default.\nnot true";
    assert_eq!(said(earlier), at(EARLIER, By::Quote));
    let later = "- The parser now splits on spaces and keeps its tests.\nsince when?";
    assert_eq!(said(later), at(LATER, By::Quote));
    assert_eq!(said(&format!("{earlier}\n{later}")), None);
    assert_eq!(said("> The settings page\nnot true"), None);
    let copied = "The settings page shows every toggle with its default.";
    assert_eq!(said(copied), None, "a copy says nothing about the answer");
}

#[test]
fn a_number_or_an_id_that_only_one_exchange_holds_points_at_it() {
    assert_eq!(said("merge #214"), at(LATER, By::Name));
    assert_eq!(said("why is #198 still open"), at(EARLIER, By::Name));
    assert_eq!(said("revert 5d6e7f8a9b"), at(EARLIER, By::Name));
}

#[test]
fn a_message_that_does_not_single_one_out_is_left_open() {
    for message in [
        "looks good",
        "do #77 now",
        "merge #214 and #198",
        "merge #214, then start on #300",
        "start on #300",
        "revert 5d6e7f9a9b",
        "the parser is still slow",
        "[Image #214] what is this",
        "[Pasted text #198 +30 lines]",
        "",
    ] {
        assert_eq!(said(message), None, "{message:?}");
    }
}
