use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use tokio::sync::RwLock;
use tokio_util::task::TaskTracker;

use super::super::*;
use super::command_failed_test::seed_closed_turn;
use super::support::{
    evaluate_turn_outcome, make_fleet_ctx, make_steerer, seed_project_and_session,
};
use crate::anthropic_cli::status::CliStatusDto;
use crate::config::persist_bootstrap::PersistLlmUsageSink;
use crate::llm::LlmRole;
use crate::llm::claude::bin_env::{FakeClaude, REFUSED_403};
use crate::llm::link_state;
use crate::machine_probe::{checking_client, claude_account_row};
use crate::state_store::LinkRow;
use crate::store::RequestStore;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::retention::RetentionPolicy;

type StoredCall = (Option<String>, String, Option<i32>);

struct Judged {
    ctx: FleetCtx,
    steerer: Steerer,
    session: uuid::Uuid,
    request: i64,
    turn: i64,
    pool: sqlx::PgPool,
    tracker: TaskTracker,
}

impl Judged {
    async fn check(&self) -> anyhow::Result<()> {
        let inputs = EvalInputs {
            eval_text: "All done.".to_owned(),
            operator_ask: "finish the export".to_owned(),
            last_user_message: "finish the export".to_owned(),
            trigger_point: "response",
            judged_turn_id: Some(self.turn),
            ..EvalInputs::default()
        };
        let outcome = evaluate_turn_outcome(
            &self.ctx,
            &self.steerer,
            self.session.to_string(),
            Some(self.request),
            inputs,
        )
        .await;
        assert_eq!(outcome.abstention, Some(Abstention::AccountRefused));
        let stored: (serde_json::Value, Option<String>) = sqlx::query_as(
            "SELECT verdict_json, reason FROM steering.evaluations ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&self.pool)
        .await?;
        assert_eq!(
            stored.0,
            serde_json::json!({"judged": false, "abstention": "claude_account_refused"})
        );
        assert!(
            stored
                .1
                .is_some_and(|reason| reason.contains("Claude refuses the account"))
        );
        Ok(())
    }

    async fn stored(&self) -> anyhow::Result<(i64, Vec<StoredCall>)> {
        self.tracker.close();
        self.tracker.wait().await;
        self.tracker.reopen();
        let admissions = sqlx::query_scalar("SELECT count(*) FROM llm.call_admissions")
            .fetch_one(&self.pool)
            .await?;
        let calls = sqlx::query_as("SELECT actor, outcome, http_status FROM llm.calls ORDER BY id")
            .fetch_all(&self.pool)
            .await?;
        Ok((admissions, calls))
    }
}

fn refused_since(began: DateTime<Utc>) -> LinkRow {
    LinkRow {
        failures: 1,
        failing_since: Some(began),
        announced: true,
        hold_until: Some(began + TimeDelta::minutes(30)),
        last_failure: Some(serde_json::json!({
            "status": 403, "message": "a payment is past due", "account": "org-a",
        })),
        ..LinkRow::default()
    }
}

fn signed_in() -> CliStatusDto {
    CliStatusDto {
        installed: true,
        binary: "claude".to_owned(),
        version: None,
        logged_in: true,
        auth_method: None,
        email: None,
        org_id: Some("org-a".to_owned()),
        org_name: None,
        subscription_type: None,
        error: None,
    }
}

#[tokio::test]
async fn a_steering_check_leaves_the_due_retry_to_the_probe() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    let pool = persist.pool().clone();
    let (project, session, session_id) =
        seed_project_and_session(&pool, "/srv/steerer-account-refused").await?;
    sqlx::query("UPDATE sessions.sessions SET kind = 'interactive', kind_rule = 'entrypoint_cli' WHERE id = $1")
        .bind(session_id)
        .execute(&pool)
        .await?;
    let (request, turn) = seed_closed_turn(&pool, session_id, project).await?;
    let mut steerer = make_steerer();
    steerer.model = "claude/haiku".to_owned();
    steerer.id = sqlx::query_scalar("SELECT id FROM steering.steerers ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await?;
    let tracker = TaskTracker::new();
    let sink = Arc::new(PersistLlmUsageSink::new(persist.clone(), tracker.clone()).await);
    let llm = OpenRouterClient::new(String::new(), "claude/haiku".to_owned(), None, None)?
        .with_role(LlmRole::Steerer)
        .with_usage_sink(sink);
    let probe = checking_client(&llm).ok_or_else(|| anyhow::anyhow!("no client"))?;
    let store = Arc::new(RwLock::new(RequestStore::new(RetentionPolicy::default())));
    let judged = Judged {
        ctx: make_fleet_ctx(store, Some(persist), llm),
        steerer,
        session,
        request,
        turn,
        pool,
        tracker,
    };
    let cli = FakeClaude::failing(REFUSED_403)?;
    let now = Utc::now();
    link_state::restore(vec![(
        link_state::CLAUDE_ACCOUNT.to_owned(),
        refused_since(now - TimeDelta::minutes(31)),
    )]);

    judged.check().await?;
    assert_eq!(cli.starts(), 0);
    assert_eq!(judged.stored().await?, (0, Vec::new()));

    let row = claude_account_row(Some(&probe), &signed_in(), now).await;
    assert!(!row.ok, "{row:?}");
    let only: StoredCall = (
        Some("claude_account_check".to_owned()),
        "http_error".to_owned(),
        Some(403),
    );
    assert_eq!(cli.starts(), 1);
    assert_eq!(judged.stored().await?, (1, vec![only.clone()]));

    assert!(!claude_account_row(Some(&probe), &signed_in(), now).await.ok);
    judged.check().await?;
    assert_eq!(cli.starts(), 1);
    assert_eq!(judged.stored().await?, (1, vec![only]));
    judged.pool.close().await;
    db.cleanup().await
}
