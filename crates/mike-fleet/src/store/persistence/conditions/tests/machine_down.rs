use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{fixture, time_condition};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::conditions::ConditionFilter;
use crate::store::persistence::fleet_repo::FleetPersist as _;

async fn machine_with_beat(
    handle: &PersistHandle,
    beat_secs_ago: Option<i64>,
) -> anyhow::Result<Uuid> {
    let machine = Uuid::new_v4();
    let name = format!("cond-{machine}");
    sqlx::query("INSERT INTO projects.machines (machine_uuid, name) VALUES ($1, $2)")
        .bind(machine)
        .bind(&name)
        .execute(handle.pool())
        .await?;
    let heartbeat = beat_secs_ago.map(|secs| Utc::now() - Duration::seconds(secs));
    sqlx::query(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, started_at, heartbeat_at)
         VALUES ($1, $2, 'shared', now() - interval '1 hour', $3)",
    )
    .bind(machine)
    .bind(Uuid::new_v4())
    .bind(heartbeat)
    .execute(handle.pool())
    .await?;
    Ok(machine)
}

#[tokio::test]
async fn conditions_list_marks_armed_condition_on_down_machine() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let slug = format!("thread-{}", Uuid::new_v4());
    let down = machine_with_beat(&f.handle, Some(240)).await?;
    let beating = machine_with_beat(&f.handle, Some(30)).await?;
    let old_build = machine_with_beat(&f.handle, None).await?;
    for machine in [down, beating, old_build] {
        let mut new = time_condition();
        new.thread_slug = Some(slug.clone());
        new.machine_uuid = machine;
        f.handle.fleet().insert_condition(&new).await?;
    }

    let listed = f
        .handle
        .fleet()
        .list_conditions(&ConditionFilter {
            thread_slug: Some(slug),
            state: Some("armed".to_owned()),
            created_by_session: None,
            limit: 50,
        })
        .await?;

    let down_of = |machine: Uuid| {
        listed
            .iter()
            .find(|row| row.machine_uuid == machine)
            .map(|row| row.machine_down)
    };
    assert_eq!(down_of(down), Some(true));
    assert_eq!(down_of(beating), Some(false));
    assert_eq!(down_of(old_build), Some(false));
    assert!(listed.iter().all(|row| {
        row.machine_name
            .as_deref()
            .is_some_and(|name| name.starts_with("cond-"))
    }));
    Ok(())
}
