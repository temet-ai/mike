use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::process::Command;
use tokio::sync::Mutex;

const STATUS_TIMEOUT: Duration = Duration::from_secs(15);
const CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyLogin {
    NotInstalled,
    SignedOut(String),
    SignedIn(String),
}

static CACHE: Mutex<Option<(Instant, AgyLogin)>> = Mutex::const_new(None);

fn quota_line(line: &str) -> Option<String> {
    let mut fields = line.split('\t');
    let group = fields.next()?.trim();
    let bucket = fields.next()?.trim();
    let left = fields.next()?.trim();
    (!group.is_empty() && !left.is_empty()).then(|| format!("{group} {bucket} {left}"))
}

pub fn quota_summary(response: &str) -> String {
    response
        .lines()
        .filter_map(quota_line)
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn classify(success: bool, stdout: &str, stderr: &str) -> AgyLogin {
    let report = serde_json::from_str::<Value>(stdout.trim()).ok();
    let status = report
        .as_ref()
        .and_then(|r| r.get("status").and_then(Value::as_str));
    if success && status == Some("SUCCESS") {
        let response = report
            .as_ref()
            .and_then(|r| r.get("response").and_then(Value::as_str))
            .unwrap_or("");
        return AgyLogin::SignedIn(quota_summary(response));
    }
    let said = report
        .as_ref()
        .and_then(|r| r.get("error").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            [stderr, stdout]
                .into_iter()
                .map(str::trim)
                .find(|s| !s.is_empty())
        })
        .unwrap_or("`agy usage` reported no login")
        .to_owned();
    AgyLogin::SignedOut(said)
}

async fn probe(bin: &str) -> AgyLogin {
    let child = Command::new(bin)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn();
    let child = match child {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return AgyLogin::NotInstalled,
        Err(e) => return AgyLogin::SignedOut(format!("`agy usage` could not start: {e}")),
    };
    match tokio::time::timeout(STATUS_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => classify(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ),
        Ok(Err(e)) => AgyLogin::SignedOut(format!("`agy usage` failed: {e}")),
        Err(_) => AgyLogin::SignedOut(format!(
            "`{bin} usage` did not answer within {}s",
            STATUS_TIMEOUT.as_secs()
        )),
    }
}

pub async fn login_status(bin: &str) -> AgyLogin {
    let mut guard = CACHE.lock().await;
    if let Some((at, login)) = guard.as_ref()
        && at.elapsed() < CACHE_TTL
    {
        return login.clone();
    }
    let fresh = probe(bin).await;
    *guard = Some((Instant::now(), fresh.clone()));
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t51%\t2026-12-09T10:31:24Z\nGemini Models\tFive Hour Limit Remaining\t65%\t2026-12-03T14:22:33Z\n"}"#;

    #[test]
    fn classify_success_is_signed_in_with_the_quota_left() {
        assert_eq!(
            classify(true, USAGE, ""),
            AgyLogin::SignedIn(
                "Gemini Models Weekly Limit Remaining 51%; Gemini Models Five Hour Limit Remaining 65%"
                    .to_owned()
            )
        );
    }

    #[test]
    fn classify_error_status_is_signed_out_with_the_cli_error() {
        let report = r#"{"status":"ERROR","error":"Authentication required"}"#;
        assert_eq!(
            classify(true, report, "noise"),
            AgyLogin::SignedOut("Authentication required".to_owned())
        );
    }

    #[test]
    fn classify_failure_without_json_falls_back_to_stderr() {
        assert_eq!(
            classify(false, "", "not signed in\n"),
            AgyLogin::SignedOut("not signed in".to_owned())
        );
    }

    #[tokio::test]
    async fn probe_missing_binary_is_not_installed() {
        assert_eq!(
            probe("/nonexistent/mike-agy-binary").await,
            AgyLogin::NotInstalled
        );
    }
}
