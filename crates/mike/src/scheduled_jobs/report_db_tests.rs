use std::path::Path;

use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::{RunReportFile, kept_report_in};
use crate::scheduled_jobs::control::{RunRecord, Trigger};
use crate::scheduled_jobs::history;
use crate::scheduled_jobs::jobs::PROMOTE;
use crate::scheduled_jobs::runner::RunResult;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_machine};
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

async fn body_at(app: &axum::Router, id: i64) -> anyhow::Result<(u16, String, String)> {
    use tower::ServiceExt as _;
    let response = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .header("host", "127.0.0.1:9989")
                .uri(format!("/api/scheduled-jobs/runs/{id}/report"))
                .body(axum::body::Body::empty())?,
        )
        .await?;
    let kind = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok((status, kind, String::from_utf8(body.to_vec())?))
}

#[tokio::test]
async fn a_runs_report_is_the_one_that_run_wrote() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let home = tempfile::tempdir()?;
    let mut ids = Vec::new();
    for body in [Some("first run"), Some("second run"), None] {
        let run = alarmed(NAMED);
        let report = match body {
            Some(body) => {
                write(home.path(), body)?;
                kept_report_in(home.path(), &run).await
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
        let newest: i64 = sqlx::query_scalar("SELECT max(id) FROM jobs.runs")
            .fetch_one(persist.pool())
            .await?;
        ids.push(newest);
    }
    let state = crate::state::AppState::new(crate::config::ProxyConfig {
        persist_enabled: true,
        database_url: Some(db.database_url.clone()),
        ..crate::config::ProxyConfig::for_tests_in_memory()
    })
    .await?;
    let app = crate::app::inspect_router(state);
    for (id, body) in ids.iter().zip(["first run", "second run"]) {
        let (status, kind, text) = body_at(&app, *id).await?;
        assert_eq!((status, text.as_str()), (200, body));
        assert_eq!(kind, "text/plain; charset=utf-8");
    }
    assert_eq!(body_at(&app, ids[2]).await?.0, 404);
    Ok(())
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
