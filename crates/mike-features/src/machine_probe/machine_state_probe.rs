use std::sync::mpsc;
use std::time::{Duration, Instant};

use tokio_util::task::TaskTracker;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::openrouter::key_probe::probe_openrouter_key;
use crate::llm::provider::LocalEndpoint;
use crate::machine_state::{Capability, CapabilityRow, Nudges};

const FAKE_KEY: &str = "sk-or-v1-RECOGNISABLE-FAKE-KEY-7f3a9c";

async fn answering(route: &str, status: u16, body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    server
}

#[test]
fn fifty_failure_nudges_in_a_minute_run_one_pass() {
    let nudges = Nudges::default();
    let mut nudger = Nudger::default();
    let start = Instant::now();
    let mut passes = 0;
    for second in 0..50u64 {
        nudges.push(Capability::OpenRouterKey);
        let now = start + Duration::from_millis(second * 1200);
        let admitted = nudger.admit(nudges.take(), now);
        if !admitted.is_empty() {
            passes += 1;
            nudger.observe(&[CapabilityRow::new(
                Capability::OpenRouterKey,
                false,
                "key rejected (401)".to_owned(),
            )]);
        }
    }
    assert_eq!(passes, 1);
}

#[test]
fn nudge_gap_while_failing_doubles_to_the_probe_period() -> anyhow::Result<()> {
    let mut nudger = Nudger::default();
    let mut now = Instant::now();
    let failing = [CapabilityRow::new(
        Capability::LocalLlmEndpoint,
        false,
        None,
    )];
    let mut gaps = Vec::new();
    for _ in 0..5 {
        assert_eq!(
            nudger.admit([Capability::LocalLlmEndpoint], now),
            vec![Capability::LocalLlmEndpoint]
        );
        nudger.observe(&failing);
        let Some(gap) = nudger.gap(Capability::LocalLlmEndpoint) else {
            anyhow::bail!("an admitted capability has no gate");
        };
        gaps.push(gap.as_secs() / 60);
        now += gap;
    }
    assert_eq!(gaps, vec![2, 4, 8, 10, 10]);
    nudger.observe(&[CapabilityRow::new(Capability::LocalLlmEndpoint, true, None)]);
    assert_eq!(
        nudger.gap(Capability::LocalLlmEndpoint),
        Some(Duration::from_secs(120))
    );
    Ok(())
}

#[tokio::test]
async fn key_limit_403_reads_key_not_ok() {
    let server = answering(
        "/key",
        403,
        r#"{"error":{"message":"Key limit exceeded","code":403}}"#,
    )
    .await;
    let found = probe_openrouter_key(&reqwest::Client::new(), &server.uri(), FAKE_KEY).await;
    let row = found.capability_row();
    assert_eq!(row.capability, Capability::OpenRouterKey);
    assert!(!row.ok);
    assert_eq!(row.detail.as_deref(), Some("key limit exceeded (403)"));
}

#[tokio::test]
async fn probe_rows_never_hold_a_key() {
    let client = reqwest::Client::new();
    let mut rows = Vec::new();
    for status in [401, 200] {
        let openrouter = answering("/key", status, r#"{"data":{}}"#).await;
        rows.push(
            probe_openrouter_key(&client, &openrouter.uri(), FAKE_KEY)
                .await
                .capability_row(),
        );
        let local = answering("/v1/models", status, r#"{"data":[]}"#).await;
        let endpoint = LocalEndpoint {
            url: format!("{}/v1", local.uri()),
            api_key_env: "MIKE_LOCAL_LLM_API_KEY".to_owned(),
        };
        rows.extend(probe_local(&client, &endpoint, FAKE_KEY).await);
    }
    assert_eq!(rows.len(), 6, "{rows:?}");
    assert!(
        rows.iter()
            .any(|row| row.capability == Capability::LocalLlmKey && !row.ok),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.capability == Capability::OpenRouterKey && row.ok),
        "{rows:?}"
    );
    for row in &rows {
        let detail = row.detail.as_deref().unwrap_or_default();
        assert!(!detail.contains(FAKE_KEY), "{row:?}");
        assert!(!detail.contains("RECOGNISABLE"), "{row:?}");
    }
}

#[tokio::test]
async fn sidecar_user_agent_recorded_without_await() {
    assert_eq!(sidecar_version("proxy-forward/0.9.1 health"), Some("0.9.1"));
    assert_eq!(
        sidecar_version("proxy-forward/0.9.1+abc1234 health"),
        Some("0.9.1+abc1234")
    );
    for refused in [
        "curl/8.0",
        "proxy-forward/0.9.1",
        "proxy-forward/ health",
        "proxy-forward/0.9.1+ health",
        "proxy-forward/0.9 1 health",
        "proxy-forward/0.9.1+abc+def health",
    ] {
        assert_eq!(sidecar_version(refused), None, "{refused}");
    }

    let throttle = SidecarThrottle::default();
    assert!(throttle.admit(Duration::ZERO));
    assert!(!throttle.admit(Duration::from_secs(59)));
    assert!(throttle.admit(Duration::from_secs(61)));

    let user_agent = Some("proxy-forward/0.9.1+abc1234 health");
    let tracker = TaskTracker::new();
    let (sent, received) = mpsc::channel();
    let throttle = SidecarThrottle::default();
    let spawned = note_sidecar_with(user_agent, &throttle, Duration::ZERO, |version| {
        tracker.spawn(std::future::pending::<()>());
        let _ = sent.send(version);
    });
    assert!(spawned);
    assert_eq!(tracker.len(), 1);
    assert_eq!(received.try_recv().ok().as_deref(), Some("0.9.1+abc1234"));

    let again = note_sidecar_with(user_agent, &throttle, Duration::from_secs(30), |_| {
        tracker.spawn(std::future::pending::<()>());
    });
    assert!(!again);
    assert_eq!(tracker.len(), 1);
}

fn capabilities_with(rows: &[(Capability, bool)]) -> crate::machine_state::Capabilities {
    let now = chrono::Utc::now();
    crate::machine_state::Capabilities::from_rows(rows.iter().map(|(capability, ok)| {
        (
            capability.as_str().to_owned(),
            crate::machine_state::CapabilityState {
                ok: *ok,
                detail: None,
                checked_at: now,
                since: now,
            },
        )
    }))
}

#[test]
fn probe_records_setting_capability() -> anyhow::Result<()> {
    use crate::llm::model_ref::Provider;
    let settings = vec![
        (
            "judge_worker.model".to_owned(),
            serde_json::json!("agy/gemini-low"),
        ),
        (
            "steerer.model".to_owned(),
            serde_json::json!("claude/haiku"),
        ),
        ("unrelated.key".to_owned(), serde_json::json!("agy/x")),
    ];
    let capabilities = capabilities_with(&[
        (Capability::Provider(Provider::Agy), true),
        (Capability::Provider(Provider::Claude), true),
        (Capability::AgyCli, false),
        (Capability::ClaudeCli, true),
    ]);
    let held = vec!["judge_worker".to_owned(), "steerer".to_owned()];
    let rows = setting_rows(
        &settings,
        &crate::llm::provider::ProviderPolicy::default(),
        &capabilities,
        &held,
    );
    assert_eq!(rows.len(), 2, "{rows:?}");
    let Some(judge) = rows
        .iter()
        .find(|row| row.capability == Capability::setting("judge_worker.model"))
    else {
        anyhow::bail!("no setting row for judge_worker.model: {rows:?}");
    };
    assert_eq!(judge.capability.as_str(), "setting:judge_worker.model");
    assert!(!judge.ok);
    let detail = judge.detail.clone().unwrap_or_default();
    assert!(detail.ends_with(" | roles: judge_worker"), "{detail}");
    let Some(steerer) = rows
        .iter()
        .find(|row| row.capability == Capability::setting("steerer.model"))
    else {
        anyhow::bail!("no setting row for steerer.model: {rows:?}");
    };
    assert!(steerer.ok);
    assert_eq!(
        Capability::parse("setting:steerer.model"),
        Some(Capability::setting("steerer.model"))
    );
    Ok(())
}
