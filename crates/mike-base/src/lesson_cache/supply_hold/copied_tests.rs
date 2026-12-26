use chrono::{Duration, Utc};
use uuid::Uuid;

use super::*;
use crate::lesson_cache::supply_hold::{
    AskedBy, K_TURNS, LessonNews, Standing, asked, cards_supplied, forget_lessons, note_lessons,
    sent, supplies,
};
use crate::session_state::contexts::{ContextCause, ContextRow};
use crate::session_state::current;

const SENT: (i64, i32) = (1, 1);
const FADED: Standing = Standing::Faded(0.5);

fn session() -> String {
    Uuid::new_v4().to_string()
}

fn context(session: &str, cause: ContextCause) {
    current::remember(
        session,
        ContextRow {
            id: 1,
            began_at: Utc::now() + Duration::seconds(1),
            cause,
            summary_sha256: None,
        },
    );
}

fn copy_of(parent: &str) -> anyhow::Result<String> {
    let copy = session();
    let history = history_of(parent, Utc::now());
    let history = history.ok_or_else(|| anyhow::anyhow!("the parent's hold is not known"))?;
    context(&copy, ContextCause::First);
    start_from(&copy, history);
    Ok(copy)
}

fn parent_given(news: LessonNews) -> String {
    let parent = session();
    sent(&parent, "load", "load the context");
    note_lessons(&parent, &[SENT], news);
    parent
}

fn standing(session: &str) -> Standing {
    supplies(session).lesson_standing(SENT.0, SENT.1)
}

fn next_prompt(session: &str, number: u32) {
    asked(session, AskedBy::ForPrompt, &format!("prompt {number}"));
    sent(
        session,
        &format!("id {number}"),
        &format!("prompt {number}"),
    );
}

fn held_for_k_prompts(session: &str) {
    for prompt in 1..=K_TURNS {
        next_prompt(session, prompt);
        assert_eq!(standing(session), Standing::Held, "prompt {prompt}");
    }
    next_prompt(session, K_TURNS + 1);
    assert_eq!(standing(session), FADED);
}

#[test]
fn copied_line_is_held_for_k_prompts_of_the_copy_and_returns_faded() -> anyhow::Result<()> {
    let copy = copy_of(&parent_given(LessonNews::Supplied(None)))?;
    held_for_k_prompts(&copy);
    Ok(())
}

#[test]
fn copied_line_of_a_copy_is_held_by_the_copy_of_that_copy() -> anyhow::Result<()> {
    let copy = copy_of(&parent_given(LessonNews::Supplied(None)))?;
    held_for_k_prompts(&copy_of(&copy)?);
    Ok(())
}

#[test]
fn copy_whose_prompt_was_counted_before_the_hold_was_filled_holds_as_long() -> anyhow::Result<()> {
    let parent = parent_given(LessonNews::Supplied(None));
    let copy = session();
    sent(&copy, "id 1", "prompt 1");
    start_from(&copy, history_of(&parent, Utc::now()).unwrap_or_default());
    held_for_k_prompts(&copy);
    Ok(())
}

#[test]
fn lesson_that_is_not_in_the_copied_history_is_not_held() -> anyhow::Result<()> {
    let by_proxy = parent_given(LessonNews::Supplied(Some(7)));
    let only_offered = parent_given(LessonNews::Offered);
    let compacted = parent_given(LessonNews::Supplied(None));
    context(&compacted, ContextCause::Compacted);
    for parent in [by_proxy, only_offered, compacted] {
        assert_eq!(standing(&copy_of(&parent)?), Standing::Fresh);
    }

    let went_on = parent_given(LessonNews::Supplied(None));
    let before_the_lesson = Utc::now() - Duration::seconds(5);
    let copy = session();
    start_from(
        &copy,
        history_of(&went_on, before_the_lesson).unwrap_or_default(),
    );
    assert_eq!(
        standing(&copy),
        Standing::Fresh,
        "the parent got it after the copy was made"
    );
    Ok(())
}

#[test]
fn thread_card_of_the_parent_is_not_copied() -> anyhow::Result<()> {
    let parent = parent_given(LessonNews::Supplied(None));
    cards_supplied(&parent, &[(Item::Card(9), Mark::default())], None);
    let copy = copy_of(&parent)?;
    assert!(supplies(&parent).knows_a_card());
    assert!(!supplies(&copy).knows_a_card());
    Ok(())
}

#[test]
fn copied_line_is_no_supply_and_the_first_one_after_it_counts_once() -> anyhow::Result<()> {
    let copy = copy_of(&parent_given(LessonNews::Supplied(None)))?;
    note_lessons(&copy, &[SENT], LessonNews::Seen);
    assert_eq!(supplies(&copy).lesson_supplies(SENT.0), None);
    assert!(supplies(&copy).only_copied(SENT.0));
    note_lessons(&copy, &[SENT], LessonNews::Supplied(None));
    assert_eq!(supplies(&copy).lesson_supplies(SENT.0), Some(1));
    assert!(!supplies(&copy).only_copied(SENT.0));
    Ok(())
}

#[test]
fn new_revision_of_a_copied_lesson_is_not_held() -> anyhow::Result<()> {
    let copy = copy_of(&parent_given(LessonNews::Supplied(None)))?;
    assert!(supplies(&copy).holds_lesson(SENT.0, SENT.1));
    assert!(!supplies(&copy).holds_lesson(SENT.0, SENT.1 + 1));
    Ok(())
}

#[test]
fn compacted_copy_frees_its_copied_lines_and_does_not_take_them_again() -> anyhow::Result<()> {
    let parent = parent_given(LessonNews::Supplied(None));
    let copy = copy_of(&parent)?;
    context(&copy, ContextCause::Compacted);
    assert_eq!(standing(&copy), Standing::Fresh, "reported by the client");
    assert!(!supplies(&copy).only_copied(SENT.0));
    forget_lessons(&copy);
    assert!(history_is_read(&copy));
    start_from(&copy, history_of(&parent, Utc::now()).unwrap_or_default());
    assert_eq!(standing(&copy), Standing::Fresh);
    Ok(())
}

#[test]
fn line_seen_in_the_first_requests_history_is_held_for_k_prompts() {
    let copy = session();
    sent(&copy, "id 1", "prompt 1");
    note_history(&copy, &[SENT]);
    held_for_k_prompts(&copy);
}

#[test]
fn line_of_a_lesson_the_session_was_given_changes_nothing() {
    let session = parent_given(LessonNews::Supplied(None));
    note_history(&session, &[SENT]);
    assert_eq!(supplies(&session).lesson_supplies(SENT.0), Some(1));
    held_for_k_prompts(&session);
}

#[test]
fn only_the_first_request_can_tell_what_was_copied() {
    let session = session();
    assert!(!first_request_is_read(&session));
    note_history(&session, &[]);
    assert!(first_request_is_read(&session));
    note_history(&session, &[SENT]);
    assert_eq!(standing(&session), Standing::Fresh);
}

#[test]
fn hold_saved_before_copies_were_known_reads_as_given_by_the_client() -> anyhow::Result<()> {
    let saved = serde_json::json!({
        "turn": 1,
        "prompts": {},
        "items": {"lesson:1": {
            "mark": {"number": 1, "text": null},
            "at": "2026-12-26T04:58:40.133669Z",
            "turn": 1,
            "times": 1
        }}
    });
    let ledger: Ledger = serde_json::from_value(saved)?;
    assert!(!ledger.history_read);
    assert!(ledger.items["lesson:1"].is_in_the_transcript());
    Ok(())
}
