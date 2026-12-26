use serde_json::{Value, json};

use super::{AnswerBlock, NewInput, ToolOutput, read_answer, read_new_input};

const TURN: &str = "turn-2";

fn user(turn: &str, texts: &[&str]) -> Value {
    let parts: Vec<Value> = texts
        .iter()
        .map(|text| json!({"type": "input_text", "text": text}))
        .collect();
    json!({"type": "message", "role": "user", "content": parts, "id": "msg_1",
           "internal_chat_message_metadata_passthrough": {"turn_id": turn}})
}

fn developer(text: &str) -> Value {
    json!({"type": "message", "role": "developer",
           "content": [{"type": "input_text", "text": text}]})
}

fn answered() -> Value {
    json!({"type": "message", "role": "assistant",
           "content": [{"type": "output_text", "text": "Done."}]})
}

fn new_input(items: &[Value]) -> Result<NewInput, serde_json::Error> {
    let body = json!({"model": "gpt-6", "reasoning": {"effort": "high"}, "input": items});
    read_new_input(&serde_json::to_vec(&body)?, Some(TURN))
}

#[test]
fn a_first_request_gives_the_prompt_without_codex_own_context() -> anyhow::Result<()> {
    let read = new_input(&[
        json!({"type": "additional_tools", "role": "developer", "tools": []}),
        developer("You are Codex"),
        user(
            TURN,
            &[
                "# AGENTS.md instructions\n\n<INSTRUCTIONS>\nBe kind.\n</INSTRUCTIONS>",
                "<environment_context>\n  <cwd>/work</cwd>\n</environment_context>",
            ],
        ),
        user(TURN, &["what is in this folder?"]),
        json!({"type": "configuration_update", "reasoning": {"effort": "high"}}),
    ])?;
    assert_eq!(
        read,
        NewInput {
            model: Some("gpt-6".into()),
            effort: Some("high".into()),
            opens_thread: true,
            prompt: Some("what is in this folder?".into()),
            prompt_item: Some("msg_1".into()),
            last_answer: None,
            tool_outputs: Vec::new(),
        }
    );
    Ok(())
}

#[test]
fn a_tool_loop_gives_the_outputs_and_no_prompt() -> anyhow::Result<()> {
    let read = new_input(&[
        user(TURN, &["what is in this folder?"]),
        json!({"type": "reasoning", "encrypted_content": "x"}),
        json!({"type": "custom_tool_call", "call_id": "call_1", "name": "exec", "input": "ls"}),
        json!({"type": "custom_tool_call_output", "call_id": "call_1", "output": [
            {"type": "input_text", "text": "a.txt"},
            {"type": "input_image", "image_url": "data:image/png;base64,AAAA"}]}),
        developer("<command_sessions>none</command_sessions>"),
    ])?;
    assert!(!read.opens_thread);
    assert_eq!(read.prompt, None);
    assert_eq!(
        read.tool_outputs,
        [ToolOutput {
            call_id: "call_1".into(),
            content: json!([{"type": "text", "text": "a.txt"}, {"type": "text", "text": "[image]"}]),
        }]
    );
    Ok(())
}

#[test]
fn a_message_typed_while_codex_works_comes_with_the_tool_output() -> anyhow::Result<()> {
    let read = new_input(&[
        user(TURN, &["what is in this folder?"]),
        json!({"type": "function_call", "call_id": "call_1", "name": "wait", "arguments": "{}"}),
        json!({"type": "function_call_output", "call_id": "call_1", "output": "still running"}),
        user(TURN, &["only the text files"]),
    ])?;
    assert_eq!(read.prompt.as_deref(), Some("only the text files"));
    assert_eq!(read.tool_outputs[0].content, json!("still running"));
    Ok(())
}

#[test]
fn a_prompt_whose_answer_was_interrupted_stays_with_its_own_turn() -> anyhow::Result<()> {
    let read = new_input(&[
        user("turn-0", &["hello"]),
        answered(),
        user("turn-1", &["delete it all"]),
        user(
            "turn-1",
            &["<turn_aborted>\nThe user interrupted\n</turn_aborted>"],
        ),
        user(TURN, &["no, wait"]),
    ])?;
    assert_eq!(read.prompt.as_deref(), Some("no, wait"));
    assert_eq!(read.last_answer.as_deref(), Some("Done."));
    assert!(!read.opens_thread);
    Ok(())
}

#[test]
fn pictures_are_named_and_their_tags_left_out() -> anyhow::Result<()> {
    let mut message = user(TURN, &["<image name=[Image #1] path=\"/tmp/a.png\">"]);
    message["content"] = json!([
        {"type": "input_text", "text": "<image name=[Image #1] path=\"/tmp/a.png\">"},
        {"type": "input_image", "image_url": "data:image/png;base64,AAAA"},
        {"type": "input_text", "text": "</image>"},
        {"type": "input_text", "text": "why is this red?"},
    ]);
    let read = new_input(&[message])?;
    assert_eq!(read.prompt.as_deref(), Some("[image]\nwhy is this red?"));
    Ok(())
}

#[test]
fn a_plain_string_input_is_the_prompt() -> anyhow::Result<()> {
    let read = read_new_input(br#"{"model":"gpt-6","input":"hi"}"#, None)?;
    assert_eq!(read.prompt.as_deref(), Some("hi"));
    assert!(read.opens_thread);
    Ok(())
}

fn done(item: &Value) -> String {
    format!(
        "event: response.output_item.done\ndata: {}\n\n",
        json!({"type": "response.output_item.done", "output_index": 0, "item": item})
    )
}

#[test]
fn an_answer_gives_its_texts_and_calls_in_order() {
    let stream = [
        "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{}}\n\n".into(),
        done(&json!({"type": "reasoning", "id": "rs_1", "summary": []})),
        done(&answered()),
        done(
            &json!({"type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "wait",
                     "arguments": "{\"cell_id\":\"9\"}"}),
        ),
        done(
            &json!({"type": "custom_tool_call", "id": "ctc_1", "call_id": "call_2",
                     "name": "exec", "input": "ls -la"}),
        ),
    ]
    .concat();
    let answer = read_answer(stream.as_bytes());
    assert!(answer.waits_for_tools());
    assert_eq!(
        answer.blocks,
        [
            AnswerBlock::Text {
                text: "Done.".into(),
                phase: None,
            },
            AnswerBlock::Call {
                id: "call_1".into(),
                name: "wait".into(),
                input: json!({"cell_id": "9"}),
                runs_here: true,
            },
            AnswerBlock::Call {
                id: "call_2".into(),
                name: "exec".into(),
                input: json!({"input": "ls -la"}),
                runs_here: true,
            },
        ]
    );
}

#[test]
fn an_answer_ends_on_commentary_when_nothing_it_says_is_final() {
    let said = |phase: &str| {
        done(&json!({"type": "message", "phase": phase,
                     "content": [{"type": "output_text", "text": "I look."}]}))
    };
    let ends_on_commentary =
        |stream: &[String]| read_answer(stream.concat().as_bytes()).ends_on_commentary;
    assert!(ends_on_commentary(&[said("commentary")]));
    assert!(ends_on_commentary(&[said("a_phase_mike_does_not_know")]));
    for with_a_final_message in [
        [said("commentary"), said("final_answer")],
        [said("final_answer"), said("commentary")],
        [said("commentary"), done(&answered())],
    ] {
        assert!(!ends_on_commentary(&with_a_final_message));
    }
    assert!(!ends_on_commentary(&[done(&answered())]));
    assert!(!ends_on_commentary(&[]));
}

#[test]
fn every_message_keeps_the_phase_it_was_sent_with() {
    let said = |phase: &str, text: &str| {
        done(&json!({"type": "message", "phase": phase,
                     "content": [{"type": "output_text", "text": text}]}))
    };
    let stream = [
        said("commentary", "I look at the log."),
        said("final_answer", "The disk was full."),
        done(&answered()),
    ];
    let phases: Vec<_> = read_answer(stream.concat().as_bytes())
        .blocks
        .into_iter()
        .map(|block| match block {
            AnswerBlock::Text { phase, .. } => phase,
            AnswerBlock::Call { name, .. } => Some(name),
        })
        .collect();
    assert_eq!(
        phases,
        [
            Some("commentary".to_owned()),
            Some("final_answer".to_owned()),
            None
        ]
    );
}

#[test]
fn a_hosted_tool_does_not_wait_for_codex() {
    let stream = done(
        &json!({"type": "web_search_call", "id": "ws_1", "status": "completed",
                              "action": {"type": "search", "query": "rust"}}),
    );
    let answer = read_answer(stream.as_bytes());
    assert!(!answer.waits_for_tools());
    assert_eq!(
        answer.blocks,
        [AnswerBlock::Call {
            id: "ws_1".into(),
            name: "web_search".into(),
            input: json!({"type": "search", "query": "rust"}),
            runs_here: false,
        }]
    );
}
