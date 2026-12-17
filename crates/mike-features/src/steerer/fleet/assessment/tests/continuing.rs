use chrono::{Duration, Utc};
use uuid::Uuid;

use super::super::conversation::{Binding, Kept, Started};
use crate::llm::claude::thread::Conversation;

fn binding() -> Binding {
    Binding {
        machine: Uuid::from_u128(1),
        model: "claude/sonnet, effort low".to_owned(),
        prompt: "p".to_owned(),
        rubric: "v4".to_owned(),
    }
}

fn kept() -> Kept {
    binding().kept(
        Conversation {
            id: "c1".to_owned(),
            forked_from: None,
            machine: Some(Uuid::from_u128(1)),
            answered_at: Utc::now() - Duration::minutes(54),
            cached_secs: 3_600,
            tokens: 20_000,
        },
        3,
        None,
    )
}

#[test]
fn a_conversation_goes_on_only_within_its_machine_model_prompt_age_and_size() {
    let now = Utc::now();
    let binding = binding();
    let message = "x".repeat(12_000);
    let ask = |kept: &Kept| binding.may_continue(Some(kept), &message, now);
    assert_eq!(ask(&kept()), Ok(()));
    assert_eq!(
        binding.may_continue(None, &message, now),
        Err(Started::First)
    );

    let mut moved = kept();
    moved.last.machine = Some(Uuid::from_u128(2));
    assert_eq!(ask(&moved), Err(Started::OtherMachine));
    let mut model = kept();
    model.model = "claude/opus, effort low".to_owned();
    assert_eq!(ask(&model), Err(Started::OtherModel));
    let mut prompt = kept();
    prompt.prompt = "q".to_owned();
    assert_eq!(ask(&prompt), Err(Started::OtherPrompt));
    let mut rules = kept();
    rules.rubric = "v5".to_owned();
    assert_eq!(ask(&rules), Err(Started::OtherPrompt));
    let mut long = kept();
    long.last.tokens = 20_001;
    assert_eq!(ask(&long), Err(Started::TooLong));
    let mut old = kept();
    old.last.answered_at = now - Duration::minutes(56);
    assert_eq!(ask(&old), Err(Started::TooOld));
    let mut short = kept();
    short.last.cached_secs = 300;
    short.last.answered_at = now - Duration::minutes(5);
    assert_eq!(ask(&short), Err(Started::TooOld));
    short.last.answered_at = now - Duration::minutes(3);
    assert_eq!(ask(&short), Ok(()));
}
