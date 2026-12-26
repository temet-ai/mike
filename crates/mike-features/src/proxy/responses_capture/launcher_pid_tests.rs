use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use sqlx::Row;
use tower::ServiceExt;
use uuid::Uuid;

use super::relay::upstream_url;
use super::relay_test_support::*;
use super::{ResponsesState, Upstreams, routes};
use crate::session_state::EndReason;

const GONE_PID: i32 = i32::MAX - 1;

fn turn(pid: i32, session: Uuid) -> anyhow::Result<Request<Body>> {
    let cwd = format!("/tmp/launcher-pid-{session}");
    Ok(Request::post(format!("/codex/pid/{pid}/responses"))
        .header("content-type", "application/json")
        .header("authorization", "Bearer sk-fx")
        .header("session-id", session.to_string())
        .header("thread-id", session.to_string())
        .header("x-codex-turn-metadata", turn_metadata(session, &cwd))
        .body(Body::from(REQUEST))?)
}

async fn started() -> anyhow::Result<Option<(wiremock::MockServer, Harness, Uuid)>> {
    let upstream = sse_upstream("/v1/responses").await;
    let Some(h) = harness(&format!("{}/v1", upstream.uri()), "http://127.0.0.1:1").await? else {
        return Ok(None);
    };
    let session = Uuid::new_v4();
    bind_session(&h, session).await?;
    Ok(Some((upstream, h, session)))
}

async fn registration(h: &Harness, session: Uuid) -> anyhow::Result<(Option<i32>, Option<String>)> {
    let row = sqlx::query(
        "SELECT r.pid, r.boot_id FROM workspace.session_registrations r
           JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1",
    )
    .bind(session)
    .fetch_one(h.persist.pool())
    .await?;
    Ok((row.try_get("pid")?, row.try_get("boot_id")?))
}

#[test]
fn upstream_url_with_launcher_pid_drops_the_segment_and_keeps_the_query() {
    assert_eq!(
        upstream_url("https://api.openai.com/v1", "/codex/pid/4242/responses"),
        "https://api.openai.com/v1/responses"
    );
    assert_eq!(
        upstream_url(
            "https://chatgpt.com/backend-api/codex",
            "/codex/pid/4242/models?client_version=1"
        ),
        "https://chatgpt.com/backend-api/codex/models?client_version=1"
    );
}

#[tokio::test]
async fn launcher_pid_invalid_or_beside_a_launch_is_refused() -> anyhow::Result<()> {
    let home = tempfile::tempdir()?;
    let upstreams = Upstreams::from_lookup(&|_| Some("http://127.0.0.1:1".into()));
    let mut state = ResponsesState::new(reqwest::Client::new(), upstreams, None);
    state.capture_root = Some(std::sync::Arc::new(home.path().join("capture")));
    let launch = Uuid::new_v4();
    for path in [
        "/codex/pid/0/responses".to_string(),
        "/codex/pid/-7/responses".to_string(),
        "/codex/pid/seven/responses".to_string(),
        "/codex/pid/4294967295/responses".to_string(),
        "/codex/pid/4242".to_string(),
        format!("/codex/pid/4242/launch/{launch}/responses"),
        format!("/codex/launch/{launch}/pid/4242/responses"),
    ] {
        let response = routes(state.clone())
            .oneshot(Request::post(&path).body(Body::from(REQUEST))?)
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "{path} must not be relayed"
        );
        assert!(
            response
                .headers()
                .contains_key("x-mike-capture-unavailable"),
            "{path} must say that nothing was sent"
        );
    }
    Ok(())
}

#[tokio::test]
async fn register_session_with_launcher_pid_records_pid_and_boot_id() -> anyhow::Result<()> {
    let Some((upstream, mut h, session)) = started().await? else {
        return Ok(());
    };
    let response = routes(h.state.clone())
        .oneshot(turn(4242, session)?)
        .await?;
    response.into_body().collect().await?;
    next_recorded(&mut h).await?;

    let (pid, boot_id) = registration(&h, session).await?;
    assert_eq!(pid, Some(4242), "the registration holds the launcher's pid");
    assert_eq!(boot_id, *crate::workspace::boot_id::CURRENT_BOOT_ID);
    assert!(boot_id.is_some());
    let sent = upstream.received_requests().await.unwrap_or_default();
    let paths: Vec<&str> = sent.iter().map(|request| request.url.path()).collect();
    assert_eq!(paths, ["/v1/responses"]);

    let response = routes(h.state.clone())
        .oneshot(turn(4343, session)?)
        .await?;
    response.into_body().collect().await?;
    next_recorded(&mut h).await?;
    assert_eq!(
        registration(&h, session).await?.0,
        Some(4343),
        "a session resumed by another process within the minute takes that process's pid"
    );
    Ok(())
}

#[tokio::test]
async fn a_thread_codex_opens_for_a_title_is_not_on_the_roster() -> anyhow::Result<()> {
    let Some((_upstream, mut h, session)) = started().await? else {
        return Ok(());
    };
    for (source, listed) in [("thread_title", 0), ("subagent", 1)] {
        let mut request = turn(4242, session)?;
        let metadata = turn_metadata(session, &format!("/tmp/launcher-pid-{session}"));
        let metadata = metadata.replacen('{', &format!("{{\"thread_source\":\"{source}\","), 1);
        request
            .headers_mut()
            .insert("x-codex-turn-metadata", metadata.parse()?);
        let response = routes(h.state.clone()).oneshot(request).await?;
        response.into_body().collect().await?;
        next_recorded(&mut h).await?;
        let registered: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM workspace.session_registrations r
               JOIN sessions.sessions s ON s.id = r.session_id WHERE s.session_uuid = $1",
        )
        .bind(session)
        .fetch_one(h.persist.pool())
        .await?;
        assert_eq!(registered, listed, "{source}");
    }
    Ok(())
}

#[tokio::test]
async fn launcher_pid_reaped_before_its_exchange_is_recorded_stays_ended() -> anyhow::Result<()> {
    let Some((_upstream, mut h, session)) = started().await? else {
        return Ok(());
    };
    let response = routes(h.state.clone())
        .oneshot(turn(GONE_PID, session)?)
        .await?;
    let recording_held = h.state.slots.clone().acquire_many_owned(16).await?;
    response.into_body().collect().await?;

    let session_id: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(h.persist.pool())
            .await?;
    let reaped = h
        .persist
        .reap_dead_registrations(&[(session_id, EndReason::ReapedDeadPid)])
        .await?;
    assert_eq!(reaped.reaped, 1);
    h.state.registered.lock().await.clear();
    drop(recording_held);
    next_recorded(&mut h).await?;

    let row = sqlx::query(
        "SELECT r.released_at IS NOT NULL AS released, l.lifecycle, l.ended_reason
           FROM workspace.session_registrations r
           JOIN sessions.session_lifecycle l ON l.session_id = r.session_id
          WHERE r.session_id = $1",
    )
    .bind(session_id)
    .fetch_one(h.persist.pool())
    .await?;
    assert!(
        row.try_get::<bool, _>("released")?,
        "recording a finished exchange must not register its dead launcher again"
    );
    assert_eq!(row.try_get::<String, _>("lifecycle")?, "ended");
    assert_eq!(
        row.try_get::<Option<String>, _>("ended_reason")?.as_deref(),
        Some("reaped_dead_pid")
    );
    Ok(())
}

async fn capture_during_an_outage(h: &mut Harness, turn: Request<Body>) -> anyhow::Result<()> {
    let mut without_database = h.state.clone();
    without_database.persist = None;
    let response = routes(without_database).oneshot(turn).await?;
    response.into_body().collect().await?;
    assert!(next_recorded(h).await.is_err());
    h.state.tasks.close();
    h.state.tasks.wait().await;
    h.state.tasks.reopen();
    Ok(())
}

#[tokio::test]
async fn launcher_pid_survives_capture_recovery_after_an_outage() -> anyhow::Result<()> {
    let Some((_upstream, mut h, session)) = started().await? else {
        return Ok(());
    };
    capture_during_an_outage(&mut h, turn(4242, session)?).await?;

    super::recovery::recover(h.state.clone()).await;

    assert_eq!(registration(&h, session).await?.0, Some(4242));

    capture_during_an_outage(&mut h, turn(GONE_PID, session)?).await?;
    super::recovery::recover(h.state.clone()).await;

    assert_eq!(
        registration(&h, session).await?.0,
        Some(4242),
        "a recovered capture leaves a held registration with the process that holds it"
    );
    Ok(())
}
