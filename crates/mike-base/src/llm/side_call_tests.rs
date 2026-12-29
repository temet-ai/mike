use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::llm::limiter::CallLimiter;
use crate::llm::openrouter::test_support::{
    TestVerdict, client_for, client_with_limiter, test_schema, valid_response,
};

async fn answering_after(label: bool, delay: std::time::Duration) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(valid_response(label))
                .set_delay(delay),
        )
        .mount(&server)
        .await;
    server
}

pub(super) fn first_link_local(mut chain: SideCallChain) -> SideCallChain {
    if let Some(first) = chain.links.first_mut() {
        first.provider = Provider::Local;
        first.local_gate = Some(Semaphore::new(1));
    }
    chain
}

#[tokio::test]
async fn verdict_slow_local_escalates_to_the_next_link_and_cools_the_local_one()
-> anyhow::Result<()> {
    let slow = answering_after(false, std::time::Duration::from_secs(5)).await;
    let healthy = answering(true).await;
    let chain = first_link_local(
        SideCallChain::new(vec![
            link(&slow, "google/slow-local")?,
            link(&healthy, "google/second")?,
        ])
        .with_escalate_after(std::time::Duration::from_millis(50)),
    );

    let started = std::time::Instant::now();
    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;

    assert_eq!(outcome.model, "google/second");
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert!(chain.links.first().is_some_and(Link::skipped));
    Ok(())
}

#[tokio::test]
async fn verdict_local_answering_before_escalation_never_asks_the_next_link() -> anyhow::Result<()>
{
    let local = answering(true).await;
    let second = answering(false).await;
    let chain = first_link_local(
        SideCallChain::new(vec![
            link(&local, "google/fast-local")?,
            link(&second, "google/second")?,
        ])
        .with_escalate_after(std::time::Duration::from_secs(5)),
    );

    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;

    assert_eq!(outcome.model, "google/fast-local");
    assert!(
        second
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn verdict_first_link_over_its_call_ceiling_falls_through_to_second() -> anyhow::Result<()> {
    let refused = answering(false).await;
    let healthy = answering(true).await;
    let minute = std::time::Duration::from_secs(60);
    let exhausted = CallLimiter::new(1000, minute, 0, minute);
    let chain = SideCallChain::new(vec![
        client_with_limiter(&refused, exhausted)?.with_model("google/first".to_owned())?,
        link(&healthy, "google/second")?,
    ]);

    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;

    assert_eq!(outcome.value, TestVerdict { label: true });
    assert_eq!(outcome.model, "google/second");
    assert_eq!(
        refused.received_requests().await.unwrap_or_default().len(),
        0
    );
    Ok(())
}

pub(super) async fn answering(label: bool) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(label)))
        .mount(&server)
        .await;
    server
}

async fn failing(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(status))
        .mount(&server)
        .await;
    server
}

pub(super) fn link(server: &MockServer, model: &str) -> anyhow::Result<OpenRouterClient> {
    Ok(client_for(server)?.with_model(model.to_owned())?)
}

#[tokio::test]
async fn verdict_first_link_500_falls_through_to_second_and_names_it() -> anyhow::Result<()> {
    let broken = failing(500).await;
    let healthy = answering(true).await;
    let chain = SideCallChain::new(vec![
        link(&broken, "google/first")?,
        link(&healthy, "google/second")?,
    ]);

    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;

    assert_eq!(outcome.value, TestVerdict { label: true });
    assert_eq!(outcome.model, "google/second");
    assert_eq!(
        broken.received_requests().await.unwrap_or_default().len(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn verdict_breaker_opens_after_three_failures_and_skips_the_link_without_a_request()
-> anyhow::Result<()> {
    let broken = failing(500).await;
    let chain = SideCallChain::new(vec![link(&broken, "google/only")?]);

    for _ in 0..3 {
        let result = chain
            .verdict::<TestVerdict>("sys", "user", test_schema())
            .await;
        assert!(matches!(result, Err(LlmError::Http { status: 500 })));
    }
    let skipped = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(matches!(skipped, Err(LlmError::ProviderUnavailable { .. })));
    assert_eq!(
        broken.received_requests().await.unwrap_or_default().len(),
        3
    );
    Ok(())
}

#[tokio::test]
async fn verdict_every_link_failing_returns_the_last_error() -> anyhow::Result<()> {
    let first = failing(503).await;
    let second = failing(429).await;
    let chain = SideCallChain::new(vec![
        link(&first, "google/first")?,
        link(&second, "google/second")?,
    ]);

    let result = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(matches!(result, Err(LlmError::Http { status: 429 })));
    Ok(())
}

#[tokio::test]
async fn verdict_client_error_that_blames_the_request_is_returned_without_trying_the_next()
-> anyhow::Result<()> {
    let rejecting = failing(400).await;
    let healthy = answering(true).await;
    let chain = SideCallChain::new(vec![
        link(&rejecting, "google/first")?,
        link(&healthy, "google/second")?,
    ]);

    let result = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(matches!(result, Err(LlmError::Http { status: 400 })));
    assert!(
        healthy
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn verdict_out_of_credit_link_tries_the_next() -> anyhow::Result<()> {
    let unpaid = failing(402).await;
    let healthy = answering(true).await;
    let chain = SideCallChain::new(vec![
        link(&unpaid, "google/first")?,
        link(&healthy, "google/second")?.with_api_key("sk-funded".to_owned())?,
    ]);

    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;

    assert_eq!(outcome.model, "google/second");
    Ok(())
}

#[tokio::test]
async fn from_models_skips_models_the_builder_cannot_build() -> anyhow::Result<()> {
    let healthy = answering(false).await;
    let models = vec!["google/keyless".to_owned(), "google/keyed".to_owned()];

    let chain = SideCallChain::from_models(&models, &Capabilities::default(), |model| {
        (model == "google/keyed")
            .then(|| link(&healthy, model).ok())
            .flatten()
    });

    assert_eq!(chain.len(), 1);
    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;
    assert_eq!(outcome.model, "google/keyed");
    Ok(())
}

#[tokio::test]
async fn verdict_empty_chain_returns_provider_unavailable() -> anyhow::Result<()> {
    let chain = SideCallChain::from_models(&[], &Capabilities::default(), |_| None);

    let result = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(chain.is_empty());
    assert!(matches!(result, Err(LlmError::ProviderUnavailable { .. })));
    Ok(())
}

#[tokio::test]
async fn verdict_fallback_cap_skips_non_local_links_once_the_hour_is_spent() -> anyhow::Result<()> {
    let first = failing(500).await;
    let second = failing(500).await;
    let chain = SideCallChain::new(vec![
        link(&first, "google/first")?,
        link(&second, "google/second")?,
    ])
    .with_max_fallback_calls_per_hour(1);

    let result = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(matches!(result, Err(LlmError::Http { status: 500 })));
    assert_eq!(first.received_requests().await.unwrap_or_default().len(), 1);
    assert!(
        second
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn verdict_local_link_with_its_call_in_flight_is_skipped_without_a_request()
-> anyhow::Result<()> {
    let local = answering(true).await;
    let chain = SideCallChain::new(vec![link(&local, "local/gemma-4-12b")?]);
    let Some(gate) = chain.links.first().and_then(|l| l.local_gate.as_ref()) else {
        anyhow::bail!("a local link must carry a gate");
    };
    let _held = gate.try_acquire()?;

    let result = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;

    assert!(matches!(result, Err(LlmError::ProviderUnavailable { .. })));
    assert!(
        local
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn note_failure_local_busy_does_not_count_toward_the_breaker() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let local = Link::new(0, link(&server, "local/gemma-4-12b")?);
    let busy = LlmError::ProviderUnavailable {
        model: "local/gemma-4-12b".to_owned(),
        provider: "Local server",
        missing: LOCAL_BUSY.to_owned(),
    };

    for _ in 0..5 {
        SideCallChain::note_failure(&local, &busy);
    }

    assert!(!local.skipped());
    Ok(())
}

#[test]
fn is_usage_limit_matches_the_subscription_wording_case_insensitively() {
    for text in [
        "Claude Usage Limit reached",
        "rate_limit_error",
        "5-hour limit reached",
    ] {
        assert!(
            is_usage_limit(&LlmError::Transport(text.to_owned())),
            "{text}"
        );
    }
    assert!(!is_usage_limit(&LlmError::Transport(
        "connection reset".to_owned()
    )));
}

#[tokio::test]
async fn note_failure_claude_usage_limit_opens_the_breaker_at_once() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let claude = Link::new(0, link(&server, "claude/haiku")?);

    SideCallChain::note_failure(
        &claude,
        &LlmError::Transport("You've hit your usage limit".to_owned()),
    );

    assert!(claude.skipped());
    Ok(())
}

pub(super) fn knows_every_provider_and(
    extra: &[(crate::machine_state::Capability, bool)],
) -> Capabilities {
    use crate::machine_state::{Capability, CapabilityState};
    let now = chrono::Utc::now();
    let rows = Provider::ALL
        .into_iter()
        .map(|provider| (Capability::Provider(provider), true))
        .chain(extra.iter().copied())
        .map(|(capability, ok)| {
            (
                capability.as_str().to_owned(),
                CapabilityState {
                    ok,
                    detail: None,
                    checked_at: now,
                    since: now,
                },
            )
        });
    Capabilities::from_rows(rows)
}

#[tokio::test]
async fn chain_skips_links_machine_cannot_run() -> anyhow::Result<()> {
    use crate::machine_state::Capability;
    let agy = answering(true).await;
    let healthy = answering(false).await;
    let models = vec!["agy/gemini-low".to_owned(), "google/keyed".to_owned()];
    let capabilities = knows_every_provider_and(&[
        (Capability::AgyCli, false),
        (Capability::OpenRouterKey, true),
    ]);

    let chain = SideCallChain::from_models(&models, &capabilities, |model| {
        let server = if model.starts_with("agy/") {
            &agy
        } else {
            &healthy
        };
        link(server, model).ok()
    });

    assert_eq!(chain.len(), 1);
    assert_eq!(chain.left_out.len(), 1);
    assert_eq!(chain.left_out[0].model, "agy/gemini-low");
    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;
    assert_eq!(outcome.model, "google/keyed");
    assert!(agy.received_requests().await.unwrap_or_default().is_empty());
    Ok(())
}

#[tokio::test]
async fn chain_with_every_link_left_out_names_why() -> anyhow::Result<()> {
    use crate::machine_state::Capability;
    let models = vec!["agy/gemini-low".to_owned()];
    let capabilities = knows_every_provider_and(&[(Capability::AgyCli, false)]);
    let chain = SideCallChain::from_models(&models, &capabilities, |_| None);

    let Err(error) = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await
    else {
        anyhow::bail!("an empty chain answered");
    };
    assert!(error.to_string().contains("agy/gemini-low"), "{error}");
    Ok(())
}

#[tokio::test]
async fn side_chain_hands_off_on_out_of_credit() -> anyhow::Result<()> {
    crate::mike_state::credit::forget_for_tests();
    let unpaid = answering(false).await;
    let healthy = answering(true).await;
    let first = link(&unpaid, "google/first")?;
    crate::mike_state::credit::observe(
        &first.credit_scope(),
        crate::mike_state::credit::Credit::OutOfCredit,
    );
    let second = link(&healthy, "google/second")?.with_api_key("sk-other".to_owned())?;
    let chain = SideCallChain::new(vec![first, second]);

    for _ in 0..4 {
        let outcome = chain
            .verdict::<TestVerdict>("sys", "user", test_schema())
            .await?;
        assert_eq!(outcome.model, "google/second");
    }

    assert!(chain.links.first().is_some_and(|first| !first.skipped()));
    assert_eq!(
        unpaid.received_requests().await.unwrap_or_default().len(),
        0
    );
    Ok(())
}

#[tokio::test]
async fn side_call_refused_account_is_answered_by_the_next_model() -> anyhow::Result<()> {
    use crate::llm::claude::bin_env::{FakeClaude, REFUSED_403};

    let _cli = FakeClaude::failing(REFUSED_403)?;
    let next = answering(true).await;
    let chain = SideCallChain::new(vec![
        link(&next, "claude/haiku")?,
        link(&next, "google/second")?,
    ]);
    let outcome = chain
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;
    assert_eq!(outcome.model, "google/second");
    assert!(chain.links.iter().all(|link| link.pause().is_none()));
    Ok(())
}
