use tokio_util::task::TaskTracker;

use super::*;
use crate::config::persist_bootstrap::PersistLlmUsageSink;
use crate::llm::LlmRole;
use crate::llm::claude::bin_env::{FakeClaude, REFUSED_403};

async fn claude_steers(f: &mut Fixture) -> anyhow::Result<String> {
    let sink = PersistLlmUsageSink::new(f.db.clone(), TaskTracker::new()).await;
    f.ctx.llm = OpenRouterClient::new(String::new(), "claude/haiku".to_owned(), None, None)?
        .with_role(LlmRole::Steerer)
        .with_usage_sink(Arc::new(sink));
    let steerer = sqlx::query_scalar(
        "UPDATE steering.steerers SET model = 'claude/haiku' WHERE name = 'on_response'
         RETURNING uuid::text",
    )
    .fetch_one(f.db.pool())
    .await?;
    let rows = f.db.steerer().list_steerers().await?;
    f.ctx.steerer_registry = Arc::new(ArcSwap::from_pointee(SteererRegistry::from_rows(rows)));
    Ok(steerer)
}

#[tokio::test]
async fn a_check_claude_refuses_ends_at_once_with_the_reason_stored() -> anyhow::Result<()> {
    let Some(mut f) = Fixture::new().await? else {
        return Ok(());
    };
    let steerer = claude_steers(&mut f).await?;
    let cli = FakeClaude::failing(REFUSED_403)?;
    let session = f.session("person", "interactive").await?;
    for text in ["Finish the export.", "Now the import."] {
        let prompt = f.prompt(session, "operator", text).await?;
        let done = f
            .run(
                ("fleet_steerer", Actor::Steer),
                prompt,
                ("response", &steerer),
            )
            .await?;
        assert!(
            matches!(done, Completion::Accepted("evaluated", _)),
            "{done:?}"
        );
        assert_eq!(cli.starts(), 1);
    }
    let stored: Vec<(String, Value)> = sqlx::query_as(
        "SELECT status, verdict_json FROM steering.evaluations WHERE session_id = $1",
    )
    .bind(session)
    .fetch_all(f.db.pool())
    .await?;
    assert_eq!(stored.len(), 2);
    for (status, verdict) in stored {
        assert_ne!(status, "dispatched");
        assert_eq!(
            verdict,
            json!({"judged": false, "abstention": "claude_account_refused"})
        );
    }
    f.cleanup().await
}
