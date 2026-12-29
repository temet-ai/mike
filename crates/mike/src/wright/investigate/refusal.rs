use std::path::Path;

use serde_json::Value;

use crate::llm::claude::account;

pub(crate) const STDOUT_FILE: &str = "stdout.log";

pub(crate) const REFUSED_BY_API: &str = "the Claude API refused the run";

fn result_line(stdout: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(stdout).ok()?;
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .and_then(|line| serde_json::from_str(line).ok())
}

pub(crate) fn total_usd(stdout: &Path) -> Option<f64> {
    result_line(stdout)?.get("total_cost_usd")?.as_f64()
}

pub(crate) fn account_refusal(stdout: &Path) -> Option<account::Refusal> {
    account::refusal_in(&result_line(stdout)?)
}

pub(crate) fn api_refusal(stdout: &Path) -> Option<String> {
    let result = result_line(stdout)?;
    let status = result.get("api_error_status")?.as_i64()?;
    let kind = result
        .get("api_error")
        .or_else(|| result.get("api_error_type"))
        .and_then(Value::as_str)
        .unwrap_or("api_error");
    let said = result.get("result").and_then(Value::as_str).unwrap_or("");
    Some(format!("{REFUSED_BY_API} ({status} {kind}): {said}"))
}

#[cfg(test)]
mod tests {
    use super::{account_refusal, api_refusal, total_usd};

    fn written(text: &str) -> anyhow::Result<(tempfile::TempDir, std::path::PathBuf)> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("stdout.log");
        std::fs::write(&path, text)?;
        Ok((dir, path))
    }

    #[test]
    fn api_refusal_usage_limit_result_names_the_status_and_message() -> anyhow::Result<()> {
        let (_dir, path) = written(
            r#"{"type":"result","is_error":true,"api_error_status":429,"api_error_type":"rate_limit_error","api_error":"usage_limit_reached","result":"You've hit your weekly limit"}"#,
        )?;
        assert_eq!(
            api_refusal(&path).as_deref(),
            Some(
                "the Claude API refused the run (429 usage_limit_reached): You've hit your weekly limit"
            )
        );
        Ok(())
    }

    #[test]
    fn account_refusal_is_found_in_a_403_result_and_not_in_a_usage_limit() -> anyhow::Result<()> {
        let (_dir, path) = written(crate::llm::claude::bin_env::REFUSED_403)?;
        assert_eq!(account_refusal(&path).map(|found| found.status), Some(403));
        let (_dir, path) = written(crate::llm::claude::bin_env::LIMITED_429)?;
        assert_eq!(account_refusal(&path), None);
        Ok(())
    }

    #[test]
    fn total_usd_reads_the_estimate_and_is_none_without_one() -> anyhow::Result<()> {
        let (_dir, path) = written(r#"{"type":"result","total_cost_usd":1.25}"#)?;
        assert_eq!(total_usd(&path), Some(1.25));
        let (_dir, path) = written(r#"{"type":"result"}"#)?;
        assert_eq!(total_usd(&path), None);
        Ok(())
    }

    #[test]
    fn api_refusal_ordinary_result_or_missing_log_is_none() -> anyhow::Result<()> {
        let (_dir, path) = written(r#"{"type":"result","is_error":false,"result":"done"}"#)?;
        assert_eq!(api_refusal(&path), None);
        assert_eq!(api_refusal(&path.with_file_name("absent.log")), None);
        Ok(())
    }
}
