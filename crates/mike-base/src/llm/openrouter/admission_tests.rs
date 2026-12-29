use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio_util::task::TaskTracker;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::test_support::{TestVerdict, client_with_limiter, test_schema, valid_response};
use super::*;
use crate::config::persist_bootstrap::PersistLlmUsageSink;
use crate::llm::claude::account::{CHECK_ACTOR, HOLD, RETRY_EVERY};
use crate::llm::claude::bin_env::{Exit, FakeClaude, LIMITED_429, REFUSED_403};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;

async fn client(
    server: &MockServer,
    persist: PersistHandle,
    tracker: &TaskTracker,
) -> anyhow::Result<OpenRouterClient> {
    let sink = Arc::new(PersistLlmUsageSink::new(persist, tracker.clone()).await);
    Ok(client_with_limiter(
        server,
        CallLimiter::new(
            1000,
            Duration::from_secs(60),
            1000,
            Duration::from_secs(3600),
        ),
    )?
    .with_usage_sink(sink)
    .with_role(LlmRole::SideCall))
}

#[tokio::test]
async fn competing_clients_dispatch_only_the_admitted_request() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("dispatch").await?;
    let session = fx
        .session_on(None, None, Some((project, None, "operator")))
        .await?;
    let session_id: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(fx.handle.pool())
            .await?;
    sqlx::query("INSERT INTO config.settings(key,value) VALUES ('session_actors.daily_call_cap','1') ON CONFLICT(key) DO UPDATE SET value = EXCLUDED.value")
        .execute(fx.handle.pool()).await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(true)))
        .expect(1)
        .mount(&server)
        .await;
    let tracker = TaskTracker::new();
    let context = LlmCallContext::for_session(Some(session_id), "roster_side_call");
    let first = client(&server, fx.handle.clone(), &tracker)
        .await?
        .with_call_context(context);
    let second = client(&server, fx.second_handle(fx.other_machine).await?, &tracker)
        .await?
        .with_call_context(context);
    let schema = test_schema();
    let (a, b) = tokio::join!(
        first.attempt_verdict::<TestVerdict>("system", "user", &schema),
        second.attempt_verdict::<TestVerdict>("system", "user", &schema),
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(
        matches!(a, Err(LlmError::SessionCapReached { .. }))
            || matches!(b, Err(LlmError::SessionCapReached { .. }))
    );
    tracker.close();
    tracker.wait().await;
    server.verify().await;
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn capped_subject_refusals_preserve_other_subjects_local_capacity() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("local-capacity").await?;
    let first = fx
        .session_on(None, None, Some((project, None, "operator")))
        .await?;
    let second = fx
        .session_on(None, None, Some((project, None, "operator")))
        .await?;
    let sessions: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM sessions.sessions WHERE session_uuid = ANY($1) ORDER BY id",
    )
    .bind(vec![first, second])
    .fetch_all(fx.handle.pool())
    .await?;
    sqlx::query("INSERT INTO config.settings(key,value) VALUES ('session_actors.daily_call_cap','1') ON CONFLICT(key) DO UPDATE SET value = EXCLUDED.value")
        .execute(fx.handle.pool()).await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(true)))
        .expect(2)
        .mount(&server)
        .await;
    let tracker = TaskTracker::new();
    let limiter = Arc::new(CallLimiter::new(
        2,
        Duration::from_secs(60),
        2,
        Duration::from_secs(3600),
    ));
    let base = client(&server, fx.handle.clone(), &tracker)
        .await?
        .with_limiter(limiter.clone());
    let blocked = base.with_call_context(LlmCallContext::for_session(
        sessions.first().copied(),
        "roster_side_call",
    ));
    blocked
        .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
        .await?;
    for _ in 0..5 {
        assert!(matches!(
            blocked
                .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
                .await,
            Err(LlmError::SessionCapReached { .. })
        ));
    }
    assert_eq!(limiter.snapshot().calls_this_minute, 1);
    let eligible = base.with_call_context(LlmCallContext::for_session(
        sessions.get(1).copied(),
        "roster_side_call",
    ));
    eligible
        .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
        .await?;
    assert_eq!(limiter.snapshot().calls_this_minute, 2);
    tracker.close();
    tracker.wait().await;
    server.verify().await;
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn reasoning_retry_has_a_distinct_admission_and_receipt() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let server = MockServer::start().await;
    let seen = AtomicUsize::new(0);
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(move |_: &wiremock::Request| {
            if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                ResponseTemplate::new(400).set_body_string("reasoning is mandatory")
            } else {
                ResponseTemplate::new(200).set_body_json(valid_response(true))
            }
        })
        .expect(2)
        .mount(&server)
        .await;
    let tracker = TaskTracker::new();
    let client = client(&server, fx.handle.clone(), &tracker)
        .await?
        .with_runtime_settings(LlmRuntimeSettings::default());
    client
        .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
        .await?;
    tracker.close();
    tracker.wait().await;
    let rows: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT outcome, call_id FROM llm.call_admissions WHERE machine_uuid = $1 ORDER BY id",
    )
    .bind(fx.machine)
    .fetch_all(fx.handle.pool())
    .await?;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
        vec!["http_error", "ok"]
    );
    assert!(rows.iter().all(|row| row.1.is_some()));
    server.verify().await;
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unavailable_shared_admission_sends_no_request() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let server = MockServer::start().await;
    let tracker = TaskTracker::new();
    let client = client(&server, fx.handle.clone(), &tracker).await?;
    fx.handle.pool().close().await;
    let result = client
        .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
        .await;
    assert!(matches!(result, Err(LlmError::ProviderUnavailable { .. })));
    assert_eq!(
        server
            .received_requests()
            .await
            .map_or(0, |rows| rows.len()),
        0
    );
    tracker.close();
    tracker.wait().await;
    let inspector = fx.second_handle(fx.machine).await?;
    let consumed: i64 = sqlx::query_scalar("SELECT count(*) FROM llm.call_attempts")
        .fetch_one(inspector.pool())
        .await?;
    assert_eq!(consumed, 0);
    fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn unattributed_admission_keeps_a_settled_receipt_without_a_duplicate_call()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(valid_response(true)))
        .expect(1)
        .mount(&server)
        .await;
    let tracker = TaskTracker::new();
    let client = client(&server, fx.handle.clone(), &tracker)
        .await?
        .with_role(LlmRole::Unattributed);
    client
        .attempt_verdict::<TestVerdict>("system", "user", &test_schema())
        .await?;
    tracker.close();
    tracker.wait().await;
    let receipt: (String, bool, Option<i64>) = sqlx::query_as(
        "SELECT outcome, completed_at IS NOT NULL, call_id FROM llm.call_admissions WHERE machine_uuid = $1",
    ).bind(fx.machine).fetch_one(fx.handle.pool()).await?;
    assert_eq!(receipt, ("ok".to_owned(), true, None));
    let attempts: i64 = sqlx::query_scalar("SELECT count(*) FROM llm.call_attempts")
        .fetch_one(fx.handle.pool())
        .await?;
    assert_eq!(attempts, 1);
    server.verify().await;
    fx.db.cleanup().await?;
    Ok(())
}

type StoredCall = (String, Option<i32>, Option<String>);

struct RefusedAccount {
    fx: Fixture,
    tracker: TaskTracker,
    cli: FakeClaude,
    client: OpenRouterClient,
}

impl RefusedAccount {
    async fn new() -> anyhow::Result<Self> {
        let fx = Fixture::new().await?;
        let tracker = TaskTracker::new();
        let server = MockServer::start().await;
        let client = client(&server, fx.handle.clone(), &tracker)
            .await?
            .with_model("claude/haiku".to_owned())?;
        Ok(Self {
            fx,
            tracker,
            cli: FakeClaude::failing(REFUSED_403)?,
            client,
        })
    }

    async fn ask(&self) -> Result<TestVerdict, LlmError> {
        self.client.verdict("system", "user", test_schema()).await
    }

    async fn check_after(&self, waits: i32) -> anyhow::Result<Result<(), LlmError>> {
        let retry = HOLD
            .claim_retry(chrono::Utc::now() + RETRY_EVERY * waits, None)
            .ok_or_else(|| anyhow::anyhow!("no retry"))?;
        let context = LlmCallContext {
            actor: Some(CHECK_ACTOR),
            ..LlmCallContext::default()
        };
        Ok(self
            .client
            .with_call_context(context)
            .check_claude_account(retry)
            .await)
    }

    async fn stored(&self) -> anyhow::Result<(i64, Vec<StoredCall>)> {
        self.tracker.close();
        self.tracker.wait().await;
        self.tracker.reopen();
        let admissions = sqlx::query_scalar(
            "SELECT count(*) FROM llm.call_admissions WHERE provider = 'claude'",
        )
        .fetch_one(self.fx.handle.pool())
        .await?;
        let calls = sqlx::query_as(
            "SELECT outcome, http_status, actor FROM llm.calls
              WHERE model = 'claude/haiku' ORDER BY id",
        )
        .fetch_all(self.fx.handle.pool())
        .await?;
        Ok((admissions, calls))
    }
}

#[tokio::test]
async fn a_refused_account_records_one_call_and_then_only_the_check() -> anyhow::Result<()> {
    let account = RefusedAccount::new().await?;
    assert!(matches!(
        account.ask().await,
        Err(LlmError::AccountRefused { ran: true, .. })
    ));
    for _ in 0..5 {
        assert!(matches!(
            account.ask().await,
            Err(LlmError::AccountRefused { ran: false, .. })
        ));
    }
    let first: StoredCall = ("http_error".to_owned(), Some(403), None);
    assert_eq!(account.stored().await?, (1, vec![first.clone()]));
    assert_eq!(account.cli.starts(), 1);

    assert!(account.check_after(1).await?.is_err());
    assert!(account.ask().await.is_err());
    let check: StoredCall = (
        "http_error".to_owned(),
        Some(403),
        Some(CHECK_ACTOR.to_owned()),
    );
    assert_eq!(account.stored().await?, (2, vec![first, check]));
    assert_eq!(account.cli.starts(), 2);

    account.cli.reply(Exit::Success,
        r#"{"type":"result","subtype":"success","is_error":false,"structured_output":{"ok":true,"label":true}}"#,
    )?;
    assert!(account.check_after(3).await?.is_ok());
    assert!(account.ask().await.is_ok());
    account.fx.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn a_usage_limit_on_the_check_ends_the_refusal() -> anyhow::Result<()> {
    let account = RefusedAccount::new().await?;
    assert!(account.ask().await.is_err());
    account.cli.reply(Exit::Failure, LIMITED_429)?;
    assert!(account.check_after(1).await?.is_err());
    assert_eq!(HOLD.current(), None);
    assert!(matches!(
        account.ask().await,
        Err(LlmError::UsageLimited { ran: false, .. })
    ));
    account.fx.db.cleanup().await?;
    Ok(())
}
