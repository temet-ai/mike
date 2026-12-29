use std::path::Path;

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::{RunReportFile, kept_report_in};
use crate::scheduled_jobs::control::{RunRecord, Trigger};
use crate::scheduled_jobs::history;
use crate::scheduled_jobs::jobs::PROMOTE;
use crate::scheduled_jobs::runner::RunResult;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::web_repo::WebPersist as _;

const NAMED: &str = "~/.local/state/mike-learning-promotion/latest.json";

fn alarmed(path: &str) -> RunRecord {
    let now = crate::worker_state::record::now_micros();
    RunRecord {
        trigger: Trigger::Schedule,
        started_at: now,
        finished_at: now,
        duration_ms: 0,
        result: RunResult::Alarmed(3),
        tail: vec!["edited: a".to_owned(), format!("full report: {path}")],
    }
}

fn write(home: &Path, body: &str) -> anyhow::Result<()> {
    let file = home.join(NAMED.trim_start_matches("~/"));
    std::fs::create_dir_all(file.parent().unwrap_or(home))?;
    Ok(std::fs::write(file, body)?)
}

pub(crate) async fn save_alarmed_run(
    persist: &PersistHandle,
    machine: Uuid,
    home: &Path,
    body: Option<&str>,
) -> anyhow::Result<i64> {
    let run = alarmed(NAMED);
    let report = match body {
        Some(body) => {
            write(home, body)?;
            kept_report_in(home, &run).await
        }
        None => None,
    };
    assert_eq!(report.as_ref().map(|report| report.body.as_str()), body);
    let outcome = history::Outcome {
        machine: Some(machine),
        record: &run,
        consecutive_failures: 0,
        retry_after: None,
    };
    persist
        .web()
        .record_scheduled_job_run(
            &history::row(&PROMOTE, &outcome),
            Some(machine),
            report.as_ref(),
        )
        .await?;
    Ok(sqlx::query_scalar("SELECT max(id) FROM jobs.runs")
        .fetch_one(persist.pool())
        .await?)
}

#[tokio::test]
async fn a_file_the_run_did_not_write_is_not_kept() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    write(home.path(), "an earlier run's")?;
    let mut later = alarmed(NAMED);
    later.started_at = Utc::now() + TimeDelta::minutes(5);
    assert_eq!(kept_report_in(home.path(), &later).await, None);

    let outside = home.path().join("elsewhere.txt");
    std::fs::write(&outside, "not a report")?;
    let named_outside = alarmed(&outside.display().to_string());
    assert_eq!(kept_report_in(home.path(), &named_outside).await, None);

    let mut good = alarmed(NAMED);
    good.result = RunResult::Succeeded;
    assert_eq!(kept_report_in(home.path(), &good).await, None);
    assert_eq!(
        kept_report_in(home.path(), &alarmed(NAMED)).await,
        Some(RunReportFile {
            path: NAMED.to_owned(),
            body: "an earlier run's".to_owned()
        })
    );
    Ok(())
}
