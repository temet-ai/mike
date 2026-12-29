use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};

use super::control::RunRecord;
use super::runner::RunResult;
use crate::mike_state::failing::report_path;

const CLOCK_SLACK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunReportFile {
    pub(crate) path: String,
    pub(crate) body: String,
}

pub(super) async fn kept_report(run: &RunRecord) -> Option<RunReportFile> {
    let home = PathBuf::from(std::env::var_os("HOME").filter(|home| !home.is_empty())?);
    kept_report_in(&home, run).await
}

async fn kept_report_in(home: &Path, run: &RunRecord) -> Option<RunReportFile> {
    if run.result == RunResult::Succeeded {
        return None;
    }
    let path = run.tail.iter().find_map(|line| report_path(line))?;
    match written_by_the_run(home, path, run.started_at).await {
        Ok(Some(body)) => Some(RunReportFile {
            path: path.to_owned(),
            body,
        }),
        Ok(None) => None,
        Err(e) => {
            tracing::warn!(path, error = %e, "scheduled_jobs: the run's report could not be read and is not kept");
            None
        }
    }
}

async fn written_by_the_run(
    home: &Path,
    path: &str,
    started_at: DateTime<Utc>,
) -> std::io::Result<Option<String>> {
    let named = path
        .strip_prefix("~/")
        .map_or_else(|| PathBuf::from(path), |rest| home.join(rest));
    let state = tokio::fs::canonicalize(home.join(".local/state")).await?;
    let file = tokio::fs::canonicalize(named).await?;
    let written = tokio::fs::metadata(&file).await?.modified()?;
    if !file.starts_with(state) || written + CLOCK_SLACK < SystemTime::from(started_at) {
        return Ok(None);
    }
    let body = tokio::fs::read(&file).await?;
    Ok(Some(String::from_utf8_lossy(&body).replace('\0', "")))
}

#[cfg(test)]
#[path = "report_db_tests.rs"]
pub(crate) mod report_db_tests;
