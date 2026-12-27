use std::time::Duration;

use mike_base::llm::decisions::ours::local::in_prompt;
use tokio::time::Instant;

use super::*;
use crate::lesson_cache::Choice;
use crate::lesson_cache::scores::remember_choice;

fn asked_about(session: &str) -> Option<(String, Option<String>)> {
    let lessons = [Candidate {
        id: 7,
        kind: "correction",
        text: "Run the narrow test first",
        situational: false,
        topic_line: false,
    }];
    let asking = Asking {
        session_id: None,
        context_id: 0,
        lessons: &lessons,
        no_room: &[],
    };
    let context = Context {
        session,
        text: "editing the parser",
        ..Context::default()
    };
    let item = asking.subject(&context).trace.items.remove(&key(7))?;
    Some((item.item_key, item.revision))
}

#[tokio::test]
async fn an_ask_says_which_words_it_was_about_with_or_without_a_prompt_id() {
    let session = Uuid::new_v4().to_string();
    let choice = Choice {
        revision: Some(3),
        ..Choice::TEXT
    };
    remember_choice(&session, 7, (0.4, choice));
    let words = Some("3".to_owned());
    assert_eq!(
        asked_about(&session),
        Some((String::new(), words.clone())),
        "an empty key is filled in from the ask itself"
    );
    let prompt = Uuid::new_v4();
    let until = Instant::now() + Duration::from_secs(10);
    let in_a_prompt = in_prompt(prompt, until, async { asked_about(&session) }).await;
    assert_eq!(
        in_a_prompt,
        Some((format!("prompt:{prompt}/lesson:7"), words))
    );
}
