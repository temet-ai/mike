use chrono::Utc;
use serde_json::json;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::state::dependencies::DependencyRow;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn database_row_left_down_by_an_earlier_process_is_answering_after_a_healthy_reading()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test database has no host machine"))?;
    let down = DependencyRow {
        dependency: "database".to_owned(),
        scope: String::new(),
        condition: "down".to_owned(),
        since: Utc::now() - chrono::Duration::hours(3),
        detail: json!({}),
        affects_sessions: true,
        checked_at: Utc::now() - chrono::Duration::hours(3),
    };
    persist.upsert_dependency(machine, &down).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    super::refresh_capture_outage_now(&state).await;
    let mut condition = String::new();
    for _ in 0..50 {
        condition = sqlx::query_scalar(
            "SELECT condition FROM state.dependencies
              WHERE machine_uuid = $1 AND dependency = 'database'",
        )
        .bind(machine)
        .fetch_one(persist.pool())
        .await?;
        if condition == "answering" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(condition, "answering");
    db.cleanup().await
}
