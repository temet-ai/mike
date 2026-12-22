use serde_json::{Value, json};

use super::earlier_notifications;

const BASH_TOOL_USE: &str = "toolu_01TUo1VKZVFPLSkz1GvnHgDW";

fn notification_text(task: &str, tool_use: &str, status: &str) -> String {
    format!(
        "<system-reminder>\n[SYSTEM NOTIFICATION - NOT USER INPUT]\nThis is an automated background-task event.\n\n<task-notification>\n<task-id>{task}</task-id>\n<tool-use-id>{tool_use}</tool-use-id>\n<output-file>/tmp/{task}.output</output-file>\n<status>{status}</status>\n<summary>Background command \"wait\" completed (exit code 0)</summary>\n</task-notification>\n</system-reminder>"
    )
}

fn text_message(role: &str, text: &str) -> Value {
    json!({"role": role, "content": [{"type": "text", "text": text}]})
}

fn tool_result_message(text: &str) -> Value {
    json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "toolu_x", "content": text}
    ]})
}

fn completion_answered_before_capture(task: &str, tool_use: &str) -> Value {
    json!({"messages": [
        text_message("user", "start the watch"),
        text_message("assistant", "watching"),
        {"role": "user", "content": notification_text(task, tool_use, "completed")},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_y", "name": "Bash", "input": {}}]},
        tool_result_message("ok"),
        {"role": "system", "content": [{"type": "text", "text": "<total_tokens>1</total_tokens>"}]}
    ]})
}

fn ids(body: &Value) -> anyhow::Result<Vec<String>> {
    Ok(earlier_notifications(&serde_json::to_vec(body)?)
        .into_iter()
        .map(|n| n.task_id)
        .collect())
}

#[test]
fn completion_followed_by_more_messages_is_found() -> anyhow::Result<()> {
    let body = completion_answered_before_capture("b0qllsiw7", BASH_TOOL_USE);
    assert_eq!(ids(&body)?, vec!["b0qllsiw7"]);
    Ok(())
}

#[test]
fn notification_in_the_last_message_is_left_to_the_last_message_path() -> anyhow::Result<()> {
    let body = json!({"messages": [
        text_message("user", "go"),
        {"role": "user", "content": [{"type": "text", "text": notification_text("b1", "toolu_1", "completed")}]}
    ]});
    assert!(ids(&body)?.is_empty());
    Ok(())
}

#[test]
fn a_resume_after_a_notification_drops_that_notification() -> anyhow::Result<()> {
    let resumed = r#"{"success":true,"message":"Resuming agent a1","resumedAgentId":"a1"}"#;
    let body = json!({"messages": [
        {"role": "user", "content": notification_text("a1", "toolu_a", "completed")},
        tool_result_message(resumed),
        {"role": "user", "content": notification_text("b2", "toolu_b", "completed")},
        text_message("user", "next")
    ]});
    assert_eq!(ids(&body)?, vec!["b2"]);
    Ok(())
}

#[test]
fn a_notification_quoted_by_the_assistant_is_ignored() -> anyhow::Result<()> {
    let quoted = notification_text("b3", "toolu_c", "completed");
    let body = json!({"messages": [
        text_message("assistant", &quoted),
        text_message("user", "next")
    ]});
    assert!(ids(&body)?.is_empty());
    Ok(())
}
