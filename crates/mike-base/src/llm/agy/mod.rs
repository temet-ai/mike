use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader, Lines};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use super::LlmError;

pub mod login;
#[cfg(test)]
mod tests;

pub use login::{AgyLogin, login_status};

pub const MODEL_PREFIX: &str = "agy/";
pub const DEFAULT_BIN: &str = "agy";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
const SCHEMA_FILE: &str = "schema.json";
const EXIT_GRACE: Duration = Duration::from_secs(10);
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

async fn new_workdir(schema: &Value) -> Result<TempDir, LlmError> {
    let workdir = tempfile::Builder::new()
        .prefix("mike-agy-")
        .tempdir()
        .map_err(|e| transport(format!("agy workdir: {e}")))?;
    tokio::fs::write(
        workdir.path().join(SCHEMA_FILE),
        serde_json::to_vec(schema)?,
    )
    .await
    .map_err(|e| transport(format!("agy schema file: {e}")))?;
    Ok(workdir)
}

fn spawn(bin: &str, req: &AgyRequest<'_>, workdir: &Path) -> Result<Child, LlmError> {
    Command::new(bin)
        .args(exec_args(req.model, workdir, req.timeout))
        .current_dir(workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| transport(format!("agy could not start ({bin}): {e}")))
}

fn is_result(line: &str) -> bool {
    serde_json::from_str::<Value>(line)
        .ok()
        .and_then(|e| {
            e.get("event")
                .and_then(Value::as_str)
                .map(|ev| ev == "result")
        })
        .unwrap_or(false)
}

pub async fn read_to_result<R: AsyncBufRead + Unpin>(
    lines: &mut Lines<R>,
) -> std::io::Result<String> {
    let mut seen = String::new();
    while let Some(line) = lines.next_line().await? {
        seen.push_str(&line);
        seen.push('\n');
        if is_result(&line) {
            break;
        }
    }
    Ok(seen)
}

async fn read_all<R: AsyncRead + Unpin>(reader: Option<R>) -> String {
    let mut text = String::new();
    if let Some(mut reader) = reader {
        let _ = reader.read_to_string(&mut text).await;
    }
    text
}

async fn forget_conversation(bin: &str, conversation: Option<String>) {
    let Some(id) = conversation else {
        return;
    };
    let cleaned = Command::new(bin)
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
}

struct Finished<R> {
    bin: String,
    child: Child,
    rest: Lines<R>,
    workdir: TempDir,
    conversation: Option<String>,
}

fn finish_in_background<R>(finished: Finished<R>)
where
    R: AsyncBufRead + Unpin + Send + 'static,
{
    let Finished {
        bin,
        mut child,
        mut rest,
        workdir,
        conversation,
    } = finished;
    tokio::spawn(async move {
        let exited = tokio::time::timeout(EXIT_GRACE, async {
            while let Ok(Some(_)) = rest.next_line().await {}
            child.wait().await
        })
        .await;
        if exited.is_err() {
            let _ = child.kill().await;
        }
        forget_conversation(&bin, conversation).await;
        drop(workdir);
    });
}

async fn failure(mut child: Child, seen: &str, stderr: JoinHandle<String>) -> LlmError {
    let status = match tokio::time::timeout(EXIT_GRACE, child.wait()).await {
        Ok(Ok(status)) => status.to_string(),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "without exiting".to_owned(),
    };
    let stderr = stderr.await.unwrap_or_default();
    transport(format!(
        "agy exited {status}: {}",
        failure_message(seen, &stderr)
    ))
}

pub async fn run(bin: &str, req: AgyRequest<'_>) -> Result<Value, LlmError> {
    let workdir = new_workdir(req.schema).await?;
    let mut child = spawn(bin, &req, workdir.path())?;
    if let Some(mut stdin) = child.stdin.take() {
        super::child_stdin::write_prompt(&mut stdin, &stdin_message(req.system, req.user))
            .await
            .map_err(|e| transport(format!("agy stdin: {e}")))?;
    }
    let stderr = tokio::spawn(read_all(child.stderr.take()));
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| transport("agy: no stdout".to_owned()))?;
    let mut lines = BufReader::new(stdout).lines();
    let seen = tokio::time::timeout(req.timeout, read_to_result(&mut lines))
        .await
        .map_err(|_| LlmError::Timeout)?
        .map_err(|e| transport(format!("agy: {e}")))?;
    let conversation = conversation_id(&seen);
    match result_of(&seen) {
        Some(result) => {
            finish_in_background(Finished {
                bin: bin.to_owned(),
                child,
                rest: lines,
                workdir,
                conversation,
            });
            completion_payload(req.model, &result).map_err(transport)
        }
        None => {
            let error = failure(child, &seen, stderr).await;
            forget_conversation(bin, conversation).await;
            Err(error)
        }
    }
}
