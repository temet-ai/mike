use std::time::Duration;

use super::super::side_call_tests::{answering, first_link_local, link};
use super::super::{Ask, SideCallOutcome};
use super::*;
use crate::llm::OpenRouterClient;
use crate::llm::limiter::CallLimiter;
use crate::llm::openrouter::test_support::{TestVerdict, client_with_limiter, test_schema};

fn client(model: &str) -> anyhow::Result<OpenRouterClient> {
    Ok(OpenRouterClient::new(
        "sk-test".to_owned(),
        model.to_owned(),
        Some("http://127.0.0.1:9".to_owned()),
        None,
    )?)
}

fn busy() -> LlmError {
    LlmError::ProviderUnavailable {
        model: "local/test".to_owned(),
        provider: "Local server",
        missing: "local server busy".to_owned(),
    }
}

fn used_up() -> LlmError {
    LlmError::FallbackAllowanceUsed {
        limit: 60,
        wait_secs: 600,
    }
}

async fn after(secs: u64, error: LlmError) -> Settled<TestVerdict> {
    tokio::time::sleep(Duration::from_secs(secs)).await;
    Err(error)
}

async fn raced(
    (local_secs, local_error): (u64, LlmError),
    (next_secs, next_error): (u64, LlmError),
) -> anyhow::Result<Settled<TestVerdict>> {
    let local = Link::new(0, client("local/race-test")?);
    let attempt = std::pin::pin!(after(local_secs, local_error));
    Ok(race(&local, attempt, after(next_secs, next_error)).await)
}

fn wait_of(settled: &Settled<TestVerdict>) -> Option<i32> {
    settled
        .as_ref()
        .err()
        .and_then(LlmError::refusal)
        .map(crate::llm::error::Refusal::wait_secs)
}

#[tokio::test(start_paused = true)]
async fn side_call_race_local_failure_first_is_kept() -> anyhow::Result<()> {
    let settled = raced((1, LlmError::Timeout), (5, used_up())).await?;
    assert!(matches!(settled, Err(LlmError::Timeout)), "{settled:?}");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn side_call_race_fallback_refusal_first_keeps_the_local_failure() -> anyhow::Result<()> {
    let settled = raced((5, LlmError::Timeout), (1, used_up())).await?;
    assert!(matches!(settled, Err(LlmError::Timeout)), "{settled:?}");
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn side_call_race_two_failures_report_the_later_model() -> anyhow::Result<()> {
    for (local_secs, next_secs) in [(1, 5), (5, 1)] {
        let settled = raced(
            (local_secs, LlmError::Timeout),
            (next_secs, LlmError::Http { status: 503 }),
        )
        .await?;
        assert!(matches!(settled, Err(LlmError::Http { status: 503 })));
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn side_call_two_refusals_keep_the_shorter_wait() -> anyhow::Result<()> {
    for (local_secs, next_secs) in [(1, 5), (5, 1)] {
        let local_shorter = raced((local_secs, busy()), (next_secs, used_up())).await?;
        assert_eq!(wait_of(&local_shorter), Some(60));
        let next_shorter = raced((local_secs, used_up()), (next_secs, busy())).await?;
        assert_eq!(wait_of(&next_shorter), Some(60));
    }

    let chain = SideCallChain::new(vec![client("local/test")?, client("google/second")?])
        .with_max_fallback_calls_per_hour(0);
    let ask = Ask {
        system: "sys",
        user: "user",
        schema: &test_schema(),
    };
    let local_shorter = chain.after_local::<TestVerdict>(Err(busy()), &ask).await;
    assert_eq!(wait_of(&local_shorter), Some(60));
    let usage_limit = LlmError::UsageLimited {
        ran: false,
        wait_secs: 10_800,
        message: "resets later".to_owned(),
    };
    let next_shorter = chain
        .after_local::<TestVerdict>(Err(usage_limit), &ask)
        .await;
    assert!(
        matches!(next_shorter, Err(LlmError::FallbackAllowanceUsed { .. })),
        "{next_shorter:?}"
    );
    Ok(())
}

#[tokio::test]
async fn side_call_local_failure_then_fallback_refusal_reports_the_failure() -> anyhow::Result<()> {
    let wrong_shape = answering_wrong_shape().await;
    let refused = answering(true).await;
    let minute = Duration::from_secs(60);
    let exhausted = CallLimiter::new(1000, minute, 0, minute);
    let chain = first_link_local(SideCallChain::new(vec![
        link(&wrong_shape, "google/wrong-shape-local")?,
        client_with_limiter(&refused, exhausted)?.with_model("google/refused".to_owned())?,
    ]));

    let settled: Result<SideCallOutcome<TestVerdict>, LlmError> =
        chain.verdict("sys", "user", test_schema()).await;

    assert!(matches!(settled, Err(LlmError::Schema(_))), "{settled:?}");
    assert!(
        refused
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

async fn answering_wrong_shape() -> wiremock::MockServer {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{"message": {"content": "{\"other\": 1}"}}]
            })),
        )
        .mount(&server)
        .await;
    server
}
