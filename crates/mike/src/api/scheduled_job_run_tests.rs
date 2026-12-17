use std::path::PathBuf;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;

use super::post_run_scheduled_job;
use crate::config::ProxyConfig;
use crate::scheduled_jobs::{Control, control_of, install_in_force, replace_for_tests};
use crate::state::AppState;

fn from_app() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::ORIGIN,
        HeaderValue::from_static("http://127.0.0.1:9990"),
    );
    headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9989"));
    headers
}

fn ready() -> Control {
    Control {
        started: true,
        root: Some(PathBuf::from("/srv/mike")),
        ..Control::default()
    }
}

async fn post(headers: HeaderMap, name: &str) -> anyhow::Result<(StatusCode, serde_json::Value)> {
    post_with(headers, name, None).await
}

async fn post_with(
    headers: HeaderMap,
    name: &str,
    turned_off: Option<&str>,
) -> anyhow::Result<(StatusCode, serde_json::Value)> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    install_in_force(&state.in_force);
    if let Some(key) = turned_off {
        state
            .in_force
            .set_shared_for_tests(key, serde_json::json!(false));
    }
    let response: Response =
        post_run_scheduled_job(State(state), Path(name.to_owned()), headers).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok((status, serde_json::from_slice(&bytes)?))
}

#[tokio::test]
async fn run_now_without_the_app_origin_is_forbidden_and_queues_nothing() -> anyhow::Result<()> {
    replace_for_tests("learning_promote", &ready());
    let mut headers = HeaderMap::new();
    headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:9989"));
    let (status, body) = post(headers, "learning_promote").await?;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["reason"], "not_from_app");
    assert_eq!(control_of("learning_promote").run_requested_at, None);
    Ok(())
}

#[tokio::test]
async fn run_now_while_the_job_runs_is_a_conflict_saying_so() -> anyhow::Result<()> {
    let mut running = ready();
    running.running_since = Some(chrono::Utc::now());
    replace_for_tests("lessons_commit", &running);
    let (status, body) = post(from_app(), "lessons_commit").await?;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "already_running");
    let message = body["error"].as_str().unwrap_or_default();
    assert!(message.contains("already running"), "{body}");
    Ok(())
}

#[tokio::test]
async fn run_now_for_a_turned_off_job_is_a_conflict_saying_it_is_off() -> anyhow::Result<()> {
    replace_for_tests("usage_audit", &ready());
    let key = crate::scheduled_jobs::JOBS
        .iter()
        .find(|job| job.name == "usage_audit")
        .map(|job| job.enabled_key)
        .unwrap_or_default();
    let (status, body) = post_with(from_app(), "usage_audit", Some(key)).await?;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "turned_off");
    Ok(())
}

#[tokio::test]
async fn run_now_for_an_unknown_job_is_not_found_and_names_it() -> anyhow::Result<()> {
    let (status, body) = post(from_app(), "no_such_job").await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["reason"], "unknown_job");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("no_such_job"),
        "{body}"
    );
    Ok(())
}

#[tokio::test]
async fn run_now_from_the_app_is_accepted_and_queued_for_the_worker() -> anyhow::Result<()> {
    replace_for_tests("lessons_commit", &ready());
    let (status, body) = post(from_app(), "lessons_commit").await?;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["job"], "lessons_commit");
    assert_eq!(body["already_requested"], false);
    assert!(body["run_requested_at"].is_string(), "{body}");
    assert!(control_of("lessons_commit").run_requested_at.is_some());
    Ok(())
}

#[tokio::test]
async fn run_now_on_a_machine_that_may_not_run_the_job_is_not_admitted() -> anyhow::Result<()> {
    let job = crate::scheduled_jobs::JOBS
        .iter()
        .find(|job| job.name == "learning_audit")
        .ok_or_else(|| anyhow::anyhow!("no such job"))?;
    replace_for_tests(job.name, &ready());
    let spec = crate::scheduled_jobs::spec::spec_of(job)
        .ok_or_else(|| anyhow::anyhow!("the job has no worker spec"))?;
    let record = crate::worker_state::find_or_open(None, spec).await;
    record.skipped(crate::worker_state::Skip::MachineFenced);
    let (status, body) = post(from_app(), job.name).await?;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "not_admitted");
    let message = body["error"].as_str().unwrap_or_default();
    assert!(message.contains("machine fenced"), "{body}");
    Ok(())
}
