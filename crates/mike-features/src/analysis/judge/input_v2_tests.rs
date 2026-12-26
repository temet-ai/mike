use chrono::Utc;

use super::input_v2::{
    INPUT_BUILDER_V2_FINAL, INPUT_BUILDER_V2_PROGRAM, JudgeTurnContext, Stopped,
    build_judge_input_v2,
};
use crate::wire::genuine::PromptAuthor;

fn ctx(answer: Option<&str>) -> JudgeTurnContext {
    JudgeTurnContext {
        turn_id: 1,
        session_id: 1,
        asker: PromptAuthor::Person,
        user_prompt: "fix the parser".to_owned(),
        final_answer: answer.map(str::to_owned),
        missing_answer: None,
        last_words: None,
        tool_call_count: 3,
        tool_error_count: 1,
        next_genuine_request_id: Some(9),
        next_genuine_text: Some("thanks".to_owned()),
        next_genuine_at: None,
        closed_at: Utc::now(),
        stopped: Stopped::default(),
    }
}

#[test]
fn long_requests_answers_and_replies_are_whole() {
    let long = |name: &str| format!("{name} STARTS {} {name} ENDS", "x".repeat(20_000));
    let answer = long("answer");
    let mut c = ctx(Some(&answer));
    c.user_prompt = long("request");
    c.next_genuine_text = Some(long("reply"));
    let input = build_judge_input_v2(&c);
    assert!(
        input
            .text
            .contains(&format!("ASSISTANT'S FINAL ANSWER:\n{answer}\n\nTOOL USE"))
    );
    assert!(input.text.contains(&long("request")));
    assert!(input.text.ends_with(&long("reply")));
    assert_eq!(input.builder_version, INPUT_BUILDER_V2_FINAL);
}

#[test]
fn a_turn_without_a_final_answer_says_so_and_names_the_last_words_as_no_answer() {
    let mut c = ctx(None);
    c.missing_answer = Some("still_working".to_owned());
    c.last_words = Some("Now I run it.".to_owned());
    let text = build_judge_input_v2(&c).text;
    assert!(text.contains("ASSISTANT'S FINAL ANSWER:\n(none: it was still working"));
    assert!(text.contains("WHILE IT WORKED (not an answer):\nNow I run it.\n"));
}

#[test]
fn no_next_message_renders_none() {
    let mut c = ctx(Some("done"));
    c.next_genuine_text = None;
    let input = build_judge_input_v2(&c);
    assert!(
        input
            .text
            .ends_with("OPERATOR'S NEXT GENUINE MESSAGE (automated events removed):\n(none)")
    );
    assert_eq!(input.as_of, c.closed_at);
}

#[test]
fn launcher_turn_is_labelled_as_a_programs_brief_and_its_next_prompt() {
    let mut c = ctx(Some("done"));
    c.asker = PromptAuthor::Launcher;
    c.user_prompt = "TemeT: review the plan".to_owned();
    c.next_genuine_text = Some("TemeT: the plan passed".to_owned());
    let input = build_judge_input_v2(&c);
    assert_eq!(input.builder_version, INPUT_BUILDER_V2_PROGRAM);
    assert!(input.text.starts_with(
        "PROGRAM'S BRIEF OR PROMPT (written by the program that runs this session, not a person):\nTemeT: review the plan\n"
    ));
    assert!(input.text.ends_with(
        "THE PROGRAM'S NEXT PROMPT (its reaction: review findings, failed checks, reminders):\nTemeT: the plan passed"
    ));
    assert!(!input.text.contains("OPERATOR"));
}
