use chrono::{TimeDelta, Utc};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::test_support::{TestVerdict, client_for, test_schema, valid_response};
use super::*;
use crate::llm::provider::local::install_endpoint_for_tests;
use crate::mike_state::credit::{forget_for_tests, local, observe_at};

const UNSET_KEY_ENV: &str = "MIKE_TEST_LOCAL_CALL_KEY_NEVER_SET";

struct EndpointGuard;

impl Drop for EndpointGuard {
    fn drop(&mut self) {
        install_endpoint_for_tests("", UNSET_KEY_ENV);
    }
}

async fn replying(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(status))
        .mount(&server)
        .await;
    server
}

async fn answering() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(true)))
        .mount(&server)
        .await;
    server
}

async fn posts(server: &MockServer) -> usize {
    server.received_requests().await.unwrap_or_default().len()
}

#[tokio::test]
#[serial_test::serial(llm_provider)]
async fn a_402_off_openrouter_writes_no_credit_and_on_openrouter_holds_until_a_later_success()
-> anyhow::Result<()> {
    forget_for_tests();
    let local_server = replying(402).await;
    install_endpoint_for_tests(&local_server.uri(), UNSET_KEY_ENV);
    let _endpoint = EndpointGuard;
    let local_client = client_for(&local_server)?.with_model("local/gemma-4-12b".to_owned())?;
    let scope = local_client.credit_scope();

    let local_result = local_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;
    assert!(matches!(local_result, Err(LlmError::Http { status: 402 })));
    note_final_failure(
        LlmRole::default(),
        Provider::Claude,
        &scope,
        &LlmError::Http { status: 402 },
    );
    assert_eq!(local(&scope), None);

    let unpaid = replying(402).await;
    let paid_client = client_for(&unpaid)?;
    assert_eq!(paid_client.credit_scope(), scope);
    let unpaid_result = paid_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;
    assert!(matches!(unpaid_result, Err(LlmError::Http { status: 402 })));
    assert_eq!(
        local(&scope).map(|seen| seen.credit),
        Some(Credit::OutOfCredit)
    );

    let refused = paid_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;
    assert!(matches!(refused, Err(LlmError::OutOfCredit { .. })));
    assert_eq!(posts(&unpaid).await, 1);

    forget_for_tests();
    observe_at(
        &scope,
        Credit::OutOfCredit,
        Utc::now() - TimeDelta::minutes(16),
    );
    let healthy = answering().await;
    let answered = client_for(&healthy)?
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;
    assert_eq!(answered, TestVerdict { label: true });
    assert_eq!(
        local(&scope).map(|seen| seen.credit),
        Some(Credit::Answering)
    );
    Ok(())
}

#[tokio::test]
#[serial_test::serial(llm_provider)]
async fn a_local_success_after_an_openrouter_402_leaves_credit_out() -> anyhow::Result<()> {
    forget_for_tests();
    let unpaid = replying(402).await;
    let paid_client = client_for(&unpaid)?;
    let scope = paid_client.credit_scope();
    let unpaid_result = paid_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;
    assert!(matches!(unpaid_result, Err(LlmError::Http { status: 402 })));

    let local_server = answering().await;
    install_endpoint_for_tests(&local_server.uri(), UNSET_KEY_ENV);
    let _endpoint = EndpointGuard;
    let local_client = client_for(&local_server)?.with_model("local/gemma-4-12b".to_owned())?;
    assert_eq!(local_client.credit_scope(), scope);
    let answered = local_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await?;
    assert_eq!(answered, TestVerdict { label: true });
    assert!(posts(&local_server).await >= 1, "the local call was made");
    assert_eq!(
        local(&scope).map(|seen| seen.credit),
        Some(Credit::OutOfCredit)
    );

    let refused = paid_client
        .verdict::<TestVerdict>("sys", "user", test_schema())
        .await;
    assert!(matches!(refused, Err(LlmError::OutOfCredit { .. })));
    assert_eq!(posts(&unpaid).await, 1);
    Ok(())
}
