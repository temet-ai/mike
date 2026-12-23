use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::conditions::NewCondition;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const NEVER_HOLD: usize = 20;
const FIRST_PASS: Duration = Duration::from_secs(30);

fn condition(machine: Uuid, session: Uuid, kind: &str, spec: Value) -> NewCondition {
    NewCondition {
        machine_uuid: machine,
        created_by_session: Some(session),
        project_id: None,
        thread_slug: None,
        kind: kind.to_owned(),
        spec,
        not_before: Utc::now() - chrono::Duration::hours(1),
        deadline: None,
        check_every_secs: 300,
        action: "message".to_owned(),
        target_session: Some(session),
        folder: None,
        brief: "come back to this".to_owned(),
    }
}

#[tokio::test]
async fn conditions_worker_with_twenty_that_never_hold_still_fires_a_newer_due_one()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test database has no host machine"))?;
    let session = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    for _ in 0..NEVER_HOLD {
        let ended = json!({"session_uuid": Uuid::new_v4()});
        persist
            .fleet()
            .insert_condition(&condition(machine, session, "session_ended", ended))
            .await?;
    }
    let mut due = condition(machine, session, "time", json!({}));
    due.not_before = Utc::now() - chrono::Duration::minutes(1);
    let due = persist.fleet().insert_condition(&due).await?.condition_uuid;

    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    crate::conditions::worker::spawn_conditions_worker(&state);
    let fired = tokio::time::timeout(FIRST_PASS, async {
        loop {
            let state: String =
                sqlx::query_scalar("SELECT state FROM launch.conditions WHERE condition_uuid = $1")
                    .bind(due)
                    .fetch_one(persist.pool())
                    .await?;
            if state != "armed" {
                return anyhow::Ok(state);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    state.shutdown().cancel();
    assert_eq!(
        fired.map_err(|_| anyhow::anyhow!("the due condition was never looked at"))??,
        "fired"
    );
    db.cleanup().await
}
