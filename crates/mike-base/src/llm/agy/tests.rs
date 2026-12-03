use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tokio::io::AsyncBufReadExt;

use super::*;

const SUCCESS_EVENTS: &str = r#"{"event":"init","conversation_id":"f7346cd5-9b42-411a-b502-f551db853d19","init":{"permission_mode":"always-proceed"}}
{"event":"result","result":{"conversation_id":"f7346cd5-9b42-411a-b502-f551db853d19","status":"SUCCESS","response":"Positive\n","duration_seconds":4.26,"num_turns":2,"structured_output":{"confidence":1,"label":"Positive"},"usage":{"input_tokens":28402,"output_tokens":72,"thinking_tokens":49,"cache_read_tokens":24174,"total_tokens":28474}}}
"#;

const ERROR_EVENTS: &str = r#"{"event":"init","conversation_id":"c1","init":{}}
{"event":"result","result":{"conversation_id":"c1","status":"ERROR","response":"","error":"quota exhausted for Gemini models","num_turns":0,"usage":{"input_tokens":0,"output_tokens":0}}}
"#;

#[test]
fn exec_args_send_the_prompt_on_stdin_with_every_tool_denied() {
    let args = exec_args(
        "gemini-4-hydrogen-low",
        &PathBuf::from("/tmp/w"),
        DEFAULT_TIMEOUT,
    );
    let pair = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    assert_eq!(pair("--model").as_deref(), Some("gemini-4-hydrogen-low"));
    assert_eq!(pair("--input-format").as_deref(), Some("stream-json"));
    assert_eq!(pair("--output-format").as_deref(), Some("stream-json"));
    assert_eq!(pair("--json-schema").as_deref(), Some("/tmp/w/schema.json"));
    assert_eq!(pair("--print-timeout").as_deref(), Some("120s"));
    assert!(
        !args.iter().any(|a| a.starts_with("--gemini_dir")),
        "{args:?}"
    );
    assert!(!args.iter().any(|a| a == "--log-file"), "{args:?}");
    assert_eq!(args.last().map(String::as_str), Some("-p="));
    let settings: Value =
        serde_json::from_str(&pair("--settings").unwrap_or_default()).unwrap_or(Value::Null);
    let deny: Vec<&str> = settings
        .pointer("/permissions/deny")
        .and_then(Value::as_array)
        .map(|rules| rules.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for rule in [
        "command(*)",
        "read_file(*)",
        "write_file(*)",
        "mcp(*)",
        "read_url(*)",
    ] {
        assert!(deny.contains(&rule), "{rule} missing from {deny:?}");
    }
}

#[test]
fn stdin_message_is_one_user_event_line_holding_both_parts() {
    let bytes = stdin_message("label it", "the text");
    let line = String::from_utf8(bytes).unwrap_or_default();
    assert!(line.ends_with('\n'));
    let event: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
    assert_eq!(event["event"], "user");
    let content = event["message"]["content"].as_str().unwrap_or("");
    assert!(content.contains("<instructions>\nlabel it\n</instructions>"));
    assert!(content.ends_with("the text"));
}

#[test]
fn completion_payload_success_carries_structured_output_and_usage() {
    let result = result_of(SUCCESS_EVENTS).unwrap_or(Value::Null);
    let payload = completion_payload("gemini-4-hydrogen-low", &result);
    let payload = payload.unwrap_or(Value::Null);
    let content = payload["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("");
    let parsed: Value = serde_json::from_str(content).unwrap_or(Value::Null);
    assert_eq!(parsed["label"], "Positive");
    assert_eq!(payload["id"], "f7346cd5-9b42-411a-b502-f551db853d19");
    assert_eq!(payload["usage"]["prompt_tokens"], 28402);
    assert_eq!(payload["usage"]["completion_tokens"], 72);
    assert_eq!(
        payload["usage"]["prompt_tokens_details"]["cached_tokens"],
        24174
    );
}

#[test]
fn completion_payload_error_status_returns_the_error_text() {
    let result = result_of(ERROR_EVENTS).unwrap_or(Value::Null);
    let err = completion_payload("m", &result).err().unwrap_or_default();
    assert!(err.contains("ERROR"), "{err}");
    assert!(err.contains("quota exhausted"), "{err}");
}

#[test]
fn completion_payload_without_structured_output_is_an_error() {
    let result = json!({"status": "SUCCESS", "response": "plain text"});
    let err = completion_payload("m", &result).err().unwrap_or_default();
    assert!(err.contains("no structured output"), "{err}");
}

#[test]
fn conversation_id_reads_the_id_agy_gave_the_call() {
    assert_eq!(
        conversation_id(SUCCESS_EVENTS).as_deref(),
        Some("f7346cd5-9b42-411a-b502-f551db853d19")
    );
    assert_eq!(conversation_id("not json\n"), None);
}

#[test]
fn failure_message_prefers_the_result_error_over_stderr() {
    assert_eq!(
        failure_message(ERROR_EVENTS, "ignored"),
        "quota exhausted for Gemini models"
    );
}

#[test]
fn failure_message_without_a_result_falls_back_to_stderr() {
    assert_eq!(failure_message("not json\n", "  boom \n"), "boom");
}

#[tokio::test]
async fn read_to_result_stops_at_the_result_event_and_leaves_the_rest_unread() -> anyhow::Result<()>
{
    let stream = format!("{SUCCESS_EVENTS}{{\"event\":\"shutdown\"}}\n");
    let mut lines = tokio::io::BufReader::new(stream.as_bytes()).lines();

    let seen = read_to_result(&mut lines).await?;

    assert_eq!(seen, SUCCESS_EVENTS);
    assert!(result_of(&seen).is_some());
    let next = lines.next_line().await?;
    assert_eq!(next.as_deref(), Some("{\"event\":\"shutdown\"}"));
    Ok(())
}

#[tokio::test]
async fn read_to_result_without_a_result_event_returns_everything_read() -> anyhow::Result<()> {
    let mut lines =
        tokio::io::BufReader::new(ERROR_EVENTS.lines().next().unwrap_or_default().as_bytes())
            .lines();

    let seen = read_to_result(&mut lines).await?;

    assert!(result_of(&seen).is_none());
    assert!(seen.contains("\"event\":\"init\""));
    Ok(())
}

fn fake_agy(dir: &Path, body: &str) -> anyhow::Result<PathBuf> {
    let path = dir.join("agy");
    std::fs::write(&path, format!("#!/bin/sh\ncat >/dev/null\n{body}\n"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

async fn run_fake(bin: &Path, timeout: Duration) -> Result<Value, LlmError> {
    let schema = json!({"type": "object"});
    run(
        &bin.display().to_string(),
        AgyRequest {
            model: "gemini-4-hydrogen-low",
            system: "label it",
            user: "the text",
            schema: &schema,
            timeout,
        },
    )
    .await
}

fn label_of(payload: &Value) -> Value {
    payload["choices"][0]["message"]["content"]
        .as_str()
        .and_then(|content| serde_json::from_str::<Value>(content).ok())
        .map(|parsed| parsed["label"].clone())
        .unwrap_or(Value::Null)
}

#[tokio::test]
async fn run_answers_at_the_result_event_without_waiting_for_agy_to_exit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let bin = fake_agy(
        dir.path(),
        &format!("cat <<'EOF'\n{SUCCESS_EVENTS}EOF\nexec sleep 600"),
    )?;

    let payload = run_fake(&bin, Duration::from_secs(20)).await?;

    assert_eq!(label_of(&payload), "Positive");
    Ok(())
}

#[tokio::test]
async fn run_leaves_agy_on_the_accounts_own_setup() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let bin = fake_agy(
        dir.path(),
        &format!(
            "case \"$*\" in *--gemini_dir*) exit 9 ;; esac\n[ -e \"$PWD/gemini\" ] && exit 8\ncat <<'EOF'\n{SUCCESS_EVENTS}EOF"
        ),
    )?;

    let payload = run_fake(&bin, Duration::from_secs(20)).await?;

    assert_eq!(label_of(&payload), "Positive");
    Ok(())
}

async fn wait_for_file(path: &Path) -> anyhow::Result<String> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    while tokio::time::Instant::now() < deadline {
        if let Ok(text) = tokio::fs::read_to_string(path).await {
            return Ok(text);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    anyhow::bail!("{} never appeared", path.display())
}

#[tokio::test]
async fn run_deletes_the_calls_conversation_after_agy_exits() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let marker = dir.path().join("cleaned");
    let bin = fake_agy(
        dir.path(),
        &format!(
            "if [ \"$1\" = conversations ]; then echo \"$*\" > '{}'; exit 0; fi\ncat <<'EOF'\n{SUCCESS_EVENTS}EOF",
            marker.display()
        ),
    )?;

    let payload = run_fake(&bin, Duration::from_secs(20)).await?;

    assert_eq!(label_of(&payload), "Positive");
    let cleaned = wait_for_file(&marker).await?;
    assert_eq!(
        cleaned.trim(),
        "conversations clean -y f7346cd5-9b42-411a-b502-f551db853d19"
    );
    Ok(())
}

#[tokio::test]
async fn run_without_a_result_event_reports_the_exit_and_stderr() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let bin = fake_agy(dir.path(), "echo boom >&2\nexit 3")?;

    let outcome = run_fake(&bin, Duration::from_secs(20)).await;

    let message = match outcome {
        Err(LlmError::Transport(message)) => message,
        other => anyhow::bail!("expected a transport error, got {other:?}"),
    };
    assert!(message.contains("boom"), "{message}");
    assert!(message.contains('3'), "{message}");
    Ok(())
}
