use std::time::Duration;

use mike_base::llm::decisions::ours::local::in_prompt;
use tokio::time::Instant;

use super::*;
use crate::lesson_cache::scores::remember_choice;
use crate::lesson_cache::{Choice, SelectionInputs};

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

#[test]
fn selection_inputs_preserve_the_situation_question_and_the_ordinary_lesson() {
    let session = Uuid::new_v4().to_string();
    let context = Context::for_request(&session, "run the parser tests");
    let plain = Candidate {
        id: 7,
        kind: "correction",
        text: "Check the parser",
        situational: false,
        topic_line: false,
    };
    let lessons = [
        plain,
        Candidate {
            id: 8,
            text: "When testing, run the narrow test first",
            situational: true,
            ..plain
        },
    ];
    let asking = Asking {
        session_id: None,
        context_id: 0,
        lessons: &lessons,
        no_room: &[],
    };
    let state = state::state(context.text, &context.earlier, &lessons);
    assert_eq!(asking.facts(&context), state);
    let mut expected = serde_json::Map::new();
    for lesson in lessons {
        let inputs = SelectionInputs {
            prompt_match: Some(0.4),
            situational: lesson.situational,
            ..SelectionInputs::default()
        };
        let choice = Choice {
            inputs: Some(inputs),
            revision: Some(3),
            ..Choice::TEXT
        };
        remember_choice(&session, lesson.id, (0.4, choice));
        expected.insert(key(lesson.id), inputs.flat());
    }
    let situation = features_of(&situation_key(8), &state);
    assert!(
        situation
            .as_object()
            .is_some_and(|fields| !fields.is_empty())
    );
    expected.insert(situation_key(8), situation);
    let facts = asking.facts(&context);
    assert_eq!(facts[LEARNING], Value::Object(expected));
    let items = asking.subject(&context).trace.items;
    assert!(!items.contains_key(&situation_key(7)));
    assert_eq!(items[&situation_key(8)].revision.as_deref(), Some("3"));
    assert!(items[&situation_key(8)].item_key.is_empty());
}
