use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::Command;

use super::LlmError;

pub mod login;
#[cfg(test)]
mod tests;

pub use login::{AgyLogin, login_status};

pub const MODEL_PREFIX: &str = "agy/";
pub const DEFAULT_BIN: &str = "agy";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
const SCHEMA_FILE: &str = "schema.json";
const SUCCESS: &str = "SUCCESS";
const DENIED_ACTIONS: [&str; 7] = [
    "command",
    "unsandboxed",
    "read_file",
    "write_file",
    "read_url",
    "execute_url",
    "mcp",
];

pub struct AgyRequest<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub user: &'a str,
    pub schema: &'a Value,
    pub timeout: Duration,
}

pub fn compose_prompt(system: &str, user: &str) -> String {
    format!("<instructions>\n{system}\n</instructions>\n\n{user}")
}

pub fn no_tools_settings() -> String {
    let deny: Vec<String> = DENIED_ACTIONS
        .iter()
        .map(|action| format!("{action}(*)"))
        .collect();
    json!({ "permissions": { "deny": deny } }).to_string()
}

pub fn exec_args(model: &str, workdir: &Path, timeout: Duration) -> Vec<String> {
    vec![
        "--model".to_owned(),
        model.to_owned(),
        "--input-format".to_owned(),
        "stream-json".to_owned(),
        "--output-format".to_owned(),
        "stream-json".to_owned(),
        "--json-schema".to_owned(),
        workdir.join(SCHEMA_FILE).display().to_string(),
        "--settings".to_owned(),
        no_tools_settings(),
        "--disable-slash-commands".to_owned(),
        "--print-timeout".to_owned(),
        format!("{}s", timeout.as_secs()),
        "-p=".to_owned(),
    ]
}

pub fn stdin_message(system: &str, user: &str) -> Vec<u8> {
    let mut line = json!({
        "event": "user",
        "message": { "content": compose_prompt(system, user) }
    })
    .to_string();
    line.push('\n');
    line.into_bytes()
}

fn events(stdout: &str) -> impl Iterator<Item = Value> + '_ {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
}

pub fn conversation_id(stdout: &str) -> Option<String> {
    events(stdout).find_map(|e| {
        e.get("conversation_id")
            .or_else(|| e.pointer("/result/conversation_id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    })
}

pub fn result_of(stdout: &str) -> Option<Value> {
    events(stdout)
        .filter(|e| e.get("event").and_then(Value::as_str) == Some("result"))
        .filter_map(|e| e.get("result").cloned())
        .last()
}

pub fn failure_message(stdout: &str, stderr: &str) -> String {
    result_of(stdout)
        .and_then(|r| r.get("error").and_then(Value::as_str).map(str::to_owned))
        .filter(|message| !message.trim().is_empty())
        .unwrap_or_else(|| stderr.trim().to_owned())
}

pub fn completion_payload(model: &str, result: &Value) -> Result<Value, String> {
    let status = result.get("status").and_then(Value::as_str).unwrap_or("");
    if status != SUCCESS {
        let error = result.get("error").and_then(Value::as_str).unwrap_or("");
        return Err(format!("agy finished with status {status}: {error}"));
    }
    let content = result
        .get("structured_output")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "agy returned no structured output".to_owned())?;
    let usage = result.get("usage").cloned().unwrap_or(Value::Null);
    Ok(json!({
        "id": result.get("conversation_id"),
        "model": model,
        "choices": [{
            "message": {"role": "assistant", "content": content.to_string()},
            "finish_reason": "stop"
        }],
        "usage": {
            "prompt_tokens": usage.get("input_tokens"),
            "completion_tokens": usage.get("output_tokens"),
            "completion_tokens_details": {
                "reasoning_tokens": usage.get("thinking_tokens")
            },
            "prompt_tokens_details": {
                "cached_tokens": usage.get("cache_read_tokens")
            },
            "cost": null
        }
    }))
}

fn transport(message: String) -> LlmError {
    LlmError::Transport(message)
}

fn forget_conversation(bin: &str, stdout: &str) {
    let Some(id) = conversation_id(stdout) else {
        return;
    };
    let bin = bin.to_owned();
    tokio::spawn(async move {
        let cleaned = Command::new(&bin)
            .args(["conversations", "clean", "-y", &id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await;
        if let Err(e) = cleaned {
            tracing::warn!(conversation = %id, error = %e, "agy: could not delete the call's saved conversation");
        }
    });
}

pub async fn run(bin: &str, req: AgyRequest<'_>) -> Result<Value, LlmError> {
    let workdir = tempfile::Builder::new()
        .prefix("mike-agy-")
        .tempdir()
        .map_err(|e| transport(format!("agy workdir: {e}")))?;
    tokio::fs::write(
        workdir.path().join(SCHEMA_FILE),
        serde_json::to_vec(req.schema)?,
    )
    .await
    .map_err(|e| transport(format!("agy schema file: {e}")))?;

    let mut child = Command::new(bin)
        .args(exec_args(req.model, workdir.path(), req.timeout))
        .current_dir(workdir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| transport(format!("agy could not start ({bin}): {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        super::child_stdin::write_prompt(&mut stdin, &stdin_message(req.system, req.user))
            .await
            .map_err(|e| transport(format!("agy stdin: {e}")))?;
    }

    let output = tokio::time::timeout(req.timeout, child.wait_with_output())
        .await
        .map_err(|_| LlmError::Timeout)?
        .map_err(|e| transport(format!("agy: {e}")))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    forget_conversation(bin, &stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let Some(result) = result_of(&stdout).filter(|_| output.status.success()) else {
        return Err(transport(format!(
            "agy exited {}: {}",
            output.status,
            failure_message(&stdout, &stderr)
        )));
    };
    completion_payload(req.model, &result).map_err(transport)
}
