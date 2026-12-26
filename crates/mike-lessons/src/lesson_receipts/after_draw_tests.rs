use chrono::{DateTime, Utc};

use super::{AfterDraw, Censored, Later, after_draw};
use crate::lesson_receipts::moment::Vocabulary;
use crate::lesson_receipts::obligation::read;
use crate::lesson_receipts::settle::{Call, Window};

const NONE_LATER: Later<'static> = Later {
    requests: None,
    calls: &[],
};

fn ran(command: &str, before: bool) -> Call {
    Call {
        use_id: 1,
        request_id: 1,
        at: DateTime::<Utc>::UNIX_EPOCH,
        tool: "Bash".to_owned(),
        command: Some(command.to_owned()),
        slug: None,
        failed: None,
        before,
    }
}

fn window(calls: Vec<Call>) -> Window {
    Window {
        calls,
        ..Window::default()
    }
}

fn after(text: &str, window: &Window, later: Later<'_>) -> AfterDraw {
    after_draw(&read(text, &Vocabulary::default()), window, later)
}

#[test]
fn after_draw_reads_what_the_session_did_without_asking_whether_the_lesson_arrived() {
    let text = "Run `make check` before you end.";
    let unseen = window(vec![ran("make check", false)]);
    assert_eq!(unseen.exposed_at, None);
    let found = after(text, &unseen, NONE_LATER);
    assert_eq!((found.censored, found.did), (None, Some(true)));
    assert_eq!(found.broke, None, "the lesson bans nothing");

    let idle = after(text, &window(Vec::new()), NONE_LATER);
    assert_eq!((idle.censored, idle.did), (None, Some(false)));
}

#[test]
fn after_draw_of_a_ban_says_whether_it_was_broken() {
    let text = "Never run `make deploy`.";
    let broken = after(text, &window(vec![ran("make deploy", false)]), NONE_LATER);
    assert_eq!((broken.did, broken.broke), (None, Some(true)));
    let kept = after(text, &window(vec![ran("make check", false)]), NONE_LATER);
    assert_eq!(kept.broke, Some(false));
}

#[test]
fn after_draw_with_gaps_in_the_capture_knows_what_it_saw_and_not_what_is_missing() {
    let text = "Run `make check` before you end.";
    let gaps = |calls| Window {
        unfinished_requests: 1,
        ..window(calls)
    };
    assert_eq!(
        after(text, &gaps(Vec::new()), NONE_LATER).censored,
        Some(Censored::NoCapture)
    );
    let seen = after(text, &gaps(vec![ran("make check", false)]), NONE_LATER);
    assert_eq!(seen.did, Some(true));
}

#[test]
fn after_draw_of_a_lesson_without_a_command_is_censored_and_not_a_no() {
    let found = after("Keep answers short.", &window(Vec::new()), NONE_LATER);
    assert_eq!(
        (found.censored, found.orders, found.did),
        (Some(Censored::NothingToCheck), Some(false), None)
    );
    let limited = after(
        "Never run `make deploy` on a Friday.",
        &window(Vec::new()),
        NONE_LATER,
    );
    assert_eq!(limited.censored, Some(Censored::NothingToCheck));
}

#[test]
fn after_draw_keeps_what_was_so_before_the_draw_apart() {
    let window = Window {
        named_by_prompt: vec!["make check".to_owned()],
        ..window(vec![ran("make check", true)])
    };
    let found = after("Run `make check` before you end.", &window, NONE_LATER);
    assert_eq!(
        (found.did, found.did_before, found.told),
        (Some(false), Some(true), Some(true))
    );
}

#[test]
fn after_draw_knows_a_later_repeat_only_when_requests_followed() {
    let text = "Never run `make deploy`.";
    let again = [ran("make deploy", false)];
    let later = |requests, calls| after(text, &window(Vec::new()), Later { requests, calls });
    assert_eq!(later(Some(3), &again).broke_later, Some(true));
    assert_eq!(later(Some(3), &[]).broke_later, Some(false));
    assert_eq!(later(Some(0), &[]).broke_later, None);
    assert_eq!(later(None, &[]).broke_later, None);
}

#[test]
fn unseen_says_what_the_lesson_orders_even_when_no_request_came() {
    let of =
        |text: &str| AfterDraw::unseen(&read(text, &Vocabulary::default()), Censored::NoRequest);
    let lost = of("Run `make check` before you end.");
    assert_eq!(
        (lost.censored, lost.orders, lost.bans),
        (Some(Censored::NoRequest), Some(true), Some(false))
    );
    assert_eq!(
        of("Keep answers short.").censored,
        Some(Censored::NothingToCheck),
        "a lesson that names nothing is no lost outcome"
    );
}
