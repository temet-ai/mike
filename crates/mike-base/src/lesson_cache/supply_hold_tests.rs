use super::*;
use crate::lesson_cache::relevance::{Ask, Selection};
use crate::lesson_cache::{LessonSnapshot, SessionAudience};

const LESSON: (i64, i32) = (1, 1);
const QUERY: &str = "cache invalidation";

fn mark(text: &str) -> Mark {
    Mark {
        number: None,
        text: Some(text.to_owned()),
    }
}

fn prompts(session: &str, numbers: std::ops::RangeInclusive<u32>) {
    for number in numbers {
        sent(
            session,
            &format!("id {number}"),
            &format!("prompt {number}"),
        );
    }
}

fn card(session: &str, text: &str) -> Standing {
    supplies(session).standing(Item::Card(9), |supplied| supplied.mark != mark(text))
}

fn chosen(session: &str, snapshot: &LessonSnapshot) -> Vec<(i64, f32)> {
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let ask = Ask {
        session,
        query: QUERY,
        limit: 5,
        audience: SessionAudience::Operator,
        topic_only: None,
        program: false,
    };
    let selection: Selection<'_> = snapshot.relevance.select_counted(&candidates, ask);
    let score = selection.best_score.unwrap_or_default();
    selection.chosen.iter().map(|l| (l.id, score)).collect()
}

fn one_lesson() -> LessonSnapshot {
    LessonSnapshot::from_pairs([(1, vec![("correction".into(), QUERY.into())])])
}

#[test]
fn supply_hold_card_supplied_at_a_prompt_waits_k_prompts_and_returns_faded() {
    let session = "hold-card";
    prompts(session, 1..=1);
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for prompt in 2..=K_TURNS + 1 {
        prompts(session, prompt..=prompt);
        assert_eq!(card(session, "a"), Standing::Held, "prompt {prompt}");
    }
    prompts(session, K_TURNS + 2..=K_TURNS + 2);
    let Standing::Faded(first) = card(session, "a") else {
        panic!("the card may come again");
    };
    prompts(session, K_TURNS + 3..=K_TURNS + 30);
    let later = card(session, "a").factor();
    assert!((first - 0.5).abs() < 1e-9, "{first}");
    assert!(later.is_some_and(|later| later > first && later < 1.0));
}

#[test]
fn supply_hold_lesson_supplied_at_a_prompt_waits_k_prompts_and_returns_faded() {
    let (session, snapshot) = ("hold-lesson", one_lesson());
    prompts(session, 1..=1);
    let first = chosen(session, &snapshot);
    assert_eq!(first.len(), 1);
    snapshot.relevance.holdings().hold(session, &[LESSON]);
    note_lessons(session, &[LESSON], LessonNews::Supplied(None));
    for prompt in 2..=K_TURNS + 1 {
        prompts(session, prompt..=prompt);
        assert_eq!(chosen(session, &snapshot), [], "prompt {prompt}");
    }
    prompts(session, K_TURNS + 2..=K_TURNS + 2);
    let again = chosen(session, &snapshot);
    assert_eq!(again.len(), 1);
    assert!(
        (again[0].1 - first[0].1 * 0.5).abs() < 1e-6,
        "{again:?} {first:?}"
    );
}

#[test]
fn supply_hold_new_revision_clears_the_hold() {
    let (session, mut snapshot) = ("hold-revision", one_lesson());
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Supplied(None));
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    prompts(session, 2..=2);
    assert_eq!(chosen(session, &snapshot), []);
    assert_eq!(card(session, "a"), Standing::Held);
    for lesson in snapshot.by_project.values_mut().flatten() {
        lesson.revision = 2;
    }
    assert_eq!(chosen(session, &snapshot).len(), 1);
    assert_eq!(card(session, "b"), Standing::Fresh);
}

#[test]
fn supply_hold_prompt_seen_by_tether_and_proxy_counts_once() {
    let session = "hold-both-routes";
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for prompt in 1..=K_TURNS {
        let text = format!("prompt {prompt}");
        asked(session, AskedBy::Context, &text);
        asked(session, AskedBy::ForPrompt, &text);
        sent(session, &format!("id {prompt}"), &text);
        sent(session, &format!("id {prompt}"), &text);
        assert_eq!(card(session, "a"), Standing::Held, "prompt {prompt}");
    }
    asked(session, AskedBy::Context, "one more");
    assert_eq!(card(session, "a"), Standing::Faded(0.5));
}

#[test]
fn supply_hold_same_words_typed_twice_count_as_two_prompts_on_the_proxy() {
    let session = "hold-same-words";
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for place in 0..=K_TURNS {
        sent(session, &format!("id {place}"), "continue");
    }
    assert_eq!(card(session, "a"), Standing::Faded(0.5));
}

#[test]
fn supply_hold_same_words_typed_twice_count_as_two_prompts_when_the_client_asks_first() {
    let session = "hold-same-words-client";
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for place in 1..=K_TURNS {
        asked(session, AskedBy::ForPrompt, "continue");
        asked(session, AskedBy::Context, "continue");
        assert_eq!(card(session, "a"), Standing::Held, "prompt {place}");
        sent(session, &format!("id {place}"), "continue");
    }
    asked(session, AskedBy::ForPrompt, "continue");
    assert_eq!(card(session, "a"), Standing::Faded(0.5));
}

#[test]
fn supply_hold_client_asking_after_the_request_went_out_is_the_same_prompt() {
    let session = "hold-late-ask";
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for prompt in 1..=K_TURNS {
        let text = format!("prompt {prompt}");
        sent(session, &format!("id {prompt}"), &format!("{text}\n"));
        asked(session, AskedBy::Context, &text);
        asked(session, AskedBy::ForPrompt, &text);
        assert_eq!(card(session, "a"), Standing::Held, "prompt {prompt}");
    }
    asked(session, AskedBy::Context, "one more");
    assert_eq!(card(session, "a"), Standing::Faded(0.5));
}

#[test]
fn supply_hold_request_without_a_prompt_does_not_count() {
    let session = "hold-no-prompt";
    prompts(session, 1..=1);
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    for _ in 0..=K_TURNS {
        asked(session, AskedBy::Context, "");
    }
    assert_eq!(card(session, "a"), Standing::Held);
}

#[test]
fn supply_hold_lesson_seen_again_in_the_context_does_not_start_a_new_hold() {
    let session = "hold-seen";
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Supplied(None));
    for prompt in 2..=K_TURNS + 2 {
        prompts(session, prompt..=prompt);
        note_lessons(session, &[LESSON], LessonNews::Seen);
    }
    let supplies = supplies(session);
    let standing = supplies.standing(Item::Lesson(1), |_| false);
    assert_eq!(standing, Standing::Faded(0.5));
    assert_eq!(supplies.lesson_supplies(1), Some(1));
}

#[test]
fn supply_hold_offer_to_a_confirming_client_counts_only_as_a_repeat() {
    let session = "hold-offer";
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Offered);
    assert_eq!(supplies(session).lesson_supplies(1), None);
    note_lessons(session, &[LESSON], LessonNews::Seen);
    note_lessons(session, &[LESSON], LessonNews::Offered);
    assert_eq!(supplies(session).lesson_supplies(1), Some(2));
}

#[test]
fn supply_hold_offer_seen_at_the_next_prompt_is_held_from_the_prompt_of_the_offer() {
    let (session, snapshot) = ("hold-confirmed", one_lesson());
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Offered);
    prompts(session, 2..=2);
    assert_eq!(
        chosen(session, &snapshot).len(),
        1,
        "an offer holds nothing"
    );
    note_lessons(session, &[LESSON], LessonNews::Seen);
    for prompt in 3..=K_TURNS + 1 {
        prompts(session, prompt..=prompt);
        assert_eq!(chosen(session, &snapshot), [], "prompt {prompt}");
    }
    prompts(session, K_TURNS + 2..=K_TURNS + 2);
    assert_eq!(chosen(session, &snapshot).len(), 1);
}

#[test]
fn supply_hold_new_context_frees_lessons_and_keeps_cards() {
    let session = "hold-compacted";
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Supplied(None));
    cards_supplied(session, &[(Item::Card(9), mark("a"))], None);
    forget_lessons(session);
    assert_eq!(supplies(session).lesson_supplies(1), None);
    assert_eq!(card(session, "a"), Standing::Held);
}

#[test]
fn supply_hold_stricter_of_two_standings_keeps_the_lower_factor() {
    let (fresh, held, faded) = (Standing::Fresh, Standing::Held, Standing::Faded(0.5));
    assert_eq!(fresh.stricter(faded), faded);
    assert_eq!(faded.stricter(Standing::Faded(0.7)), faded);
    assert_eq!(faded.stricter(held), held);
    assert_eq!(held.stricter(fresh), held);
    assert_eq!(fresh.stricter(fresh), fresh);
}

#[test]
fn supply_hold_request_that_was_never_sent_leaves_no_hold() {
    let session = "hold-abandoned";
    prompts(session, 1..=1);
    cards_supplied(session, &[(Item::Card(9), mark("a"))], Some(41));
    note_lessons(session, &[LESSON], LessonNews::Supplied(Some(42)));
    abandon(session, 42);
    assert_eq!(supplies(session).lesson_supplies(1), None);
    assert_eq!(card(session, "a"), Standing::Held);
    abandon(session, 41);
    assert_eq!(card(session, "a"), Standing::Fresh);
}

#[test]
fn supply_hold_repeat_that_was_never_sent_leaves_the_supply_before_it() {
    let session = "hold-abandoned-repeat";
    prompts(session, 1..=1);
    note_lessons(session, &[LESSON], LessonNews::Supplied(Some(41)));
    prompts(session, 2..=K_TURNS + 3);
    let standing = || supplies(session).standing(Item::Lesson(1), |_| false);
    let earlier = standing();
    note_lessons(session, &[LESSON], LessonNews::Supplied(Some(42)));
    note_lessons(session, &[LESSON], LessonNews::Supplied(Some(42)));
    assert_eq!(standing(), Standing::Held);
    abandon(session, 42);
    assert_eq!(standing(), earlier);
    assert_eq!(supplies(session).lesson_supplies(1), Some(1));
}
