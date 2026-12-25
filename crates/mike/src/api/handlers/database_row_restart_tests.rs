use chrono::{DateTime, Utc};
use serde_json::json;

use super::health::capture_outage::CaptureOutageEvent;
use super::health::database_row;
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::dependencies::DependencyRow;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn down(since: DateTime<Utc>, checked_at: DateTime<Utc>) -> DependencyRow {
    DependencyRow {
        dependency: "database".to_owned(),
        scope: String::new(),
        condition: "down".to_owned(),
        since,
        detail: json!({"tier": "shared", "reason": "the database keeps timing out"}),
        affects_sessions: true,
        checked_at,
    }
}

async fn row_when_answering(persist: &PersistHandle) -> anyhow::Result<serde_json::Value> {
    for _ in 0..100 {
        let detail: Option<serde_json::Value> = sqlx::query_scalar(
            "SELECT detail FROM state.dependencies
              WHERE dependency = 'database' AND condition = 'answering'",
        )
        .fetch_optional(persist.pool())
        .await?;
        if let Some(detail) = detail {
            return Ok(detail);
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    anyhow::bail!("the row still says down")
}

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
    let hours_ago = Utc::now() - chrono::Duration::hours(3);
    persist
        .upsert_dependency(machine, &down(hours_ago, hours_ago))
        .await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    super::refresh_capture_outage_now(&state).await;
    let detail = row_when_answering(&persist).await?;
    let since: DateTime<Utc> = serde_json::from_value(detail["last_down_since"].clone())?;
    assert_eq!(since.timestamp(), hours_ago.timestamp(), "{detail}");
    db.cleanup().await
}

#[tokio::test]
async fn database_row_is_answering_after_the_write_of_a_recovery_failed() -> anyhow::Result<()> {
    let (Some(db), Some(gone)) = (acquire_ephemeral_db().await?, acquire_ephemeral_db().await?)
    else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test database has no host machine"))?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    super::refresh_capture_outage_now(&state).await;
    let earlier = Utc::now() - chrono::Duration::minutes(5);
    persist
        .upsert_dependency(machine, &down(earlier, Utc::now()))
        .await?;
    let closed = gone.persist().await?;
    closed.pool().close().await;
    let mut unreachable = state.clone();
    unreachable.persist = Some(closed);
    let recovered = CaptureOutageEvent::Recovered { since: earlier };
    database_row::write(&unreachable, &recovered);
    let mut read = Err(anyhow::anyhow!("not read yet"));
    for _ in 0..3 {
        super::refresh_capture_outage_now(&state).await;
        read = row_when_answering(&persist).await;
        if read.is_ok() {
            break;
        }
    }
    read?;
    gone.cleanup().await?;
    db.cleanup().await
}

#[tokio::test]
async fn database_row_that_went_down_after_the_healthy_reading_stays_down() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test database has no host machine"))?;
    let now = Utc::now();
    persist.upsert_dependency(machine, &down(now, now)).await?;
    let healthy_before = now - chrono::Duration::seconds(5);
    let ended = persist
        .end_dependency_down(machine, "database", healthy_before)
        .await?;
    assert!(!ended);
    db.cleanup().await
}
