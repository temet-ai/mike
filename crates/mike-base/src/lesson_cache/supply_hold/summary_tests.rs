use chrono::Utc;
use uuid::Uuid;

use super::*;
use crate::lesson_cache::supply_hold::{
    AskedBy, K_TURNS, LessonNews, Mark, Standing, asked, cards_supplied, note_lessons, sent,
    supplies,
};
use crate::session_state::contexts::{ContextCause, ContextRow};
use crate::session_state::current;

const GONE: (i64, i32) = (1, 1);
const GIVEN: (i64, i32) = (2, 1);

fn compacted_at_the_prompt_that_was_given_a_lesson() -> String {
    let session = Uuid::new_v4().to_string();
    sent(&session, "id 1", "an earlier prompt");
    note_lessons(&session, &[GONE], LessonNews::Supplied(None));
    asked(&session, AskedBy::ForPrompt, "after the compaction");
    note_lessons(&session, &[GIVEN], LessonNews::Supplied(None));
    current::remember(
        &session,
        ContextRow {
            id: 1,
            began_at: Utc::now(),
            cause: ContextCause::Compacted,
            summary_sha256: None,
        },
    );
    forget_lessons(&session);
    session
}

fn standing(session: &str, lesson: (i64, i32)) -> Standing {
    supplies(session).lesson_standing(lesson.0, lesson.1)
}

#[test]
fn lesson_whose_line_is_in_the_new_context_keeps_its_place_in_the_hold() {
    let session = compacted_at_the_prompt_that_was_given_a_lesson();
    assert!(has_forgotten_lessons(&session));
    keep_lessons(&session, &[GIVEN.0]);
    assert!(!has_forgotten_lessons(&session));
    sent(&session, "id 2", "after the compaction");
    assert_eq!(standing(&session, GONE), Standing::Fresh);
    assert_eq!(supplies(&session).lesson_supplies(GIVEN.0), Some(1));
    for prompt in 1..=K_TURNS {
        asked(&session, AskedBy::ForPrompt, &format!("prompt {prompt}"));
        assert_eq!(standing(&session, GIVEN), Standing::Held, "prompt {prompt}");
    }
    asked(&session, AskedBy::ForPrompt, "one more");
    assert_eq!(standing(&session, GIVEN), Standing::Faded(0.5));
}

#[test]
fn lesson_given_again_before_the_request_is_kept_as_it_was_given() {
    let session = compacted_at_the_prompt_that_was_given_a_lesson();
    note_lessons(&session, &[GONE], LessonNews::Supplied(None));
    keep_lessons(&session, &[GONE.0]);
    assert_eq!(supplies(&session).lesson_supplies(GONE.0), Some(1));
}

#[test]
fn new_context_forgets_no_card() {
    let session = Uuid::new_v4().to_string();
    cards_supplied(&session, &[(Item::Card(9), Mark::default())], None);
    forget_lessons(&session);
    assert!(!has_forgotten_lessons(&session));
    assert!(supplies(&session).knows_a_card());
}
