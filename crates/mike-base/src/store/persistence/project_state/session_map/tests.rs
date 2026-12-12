use std::time::Duration;

use super::*;
use crate::store::persistence::project_state::fixture::Fixture;

fn flight(map: &SessionPlaceMap, id: Uuid) -> anyhow::Result<Arc<Flight>> {
    map.begin(id).map_err(|value| anyhow::anyhow!("{value:?}"))
}

#[test]
fn coalesces_misses_bounds_concurrency_and_releases_cancelled_reads() -> anyhow::Result<()> {
    let map = SessionPlaceMap::default();
    let id = Uuid::new_v4();
    let first = flight(&map, id)?;
    let waiter = flight(&map, id)?;
    assert!(Arc::ptr_eq(&first, &waiter));
    let second = flight(&map, Uuid::new_v4())?;
    assert_eq!(
        map.begin(Uuid::new_v4()).err(),
        Some(Placement::Unknown(Unknown::Overload))
    );
    assert_eq!(map.len(), 2);
    drop((first, waiter, second));
    assert_eq!(map.reads.available_permits(), 2);
    assert!(
        map.entries
            .shard(id)
            .find(id)
            .and_then(|e| e.loading.upgrade())
            .is_none()
    );
    Ok(())
}

#[test]
fn invalidation_and_reinsertion_fence_old_loads() -> anyhow::Result<()> {
    let map = SessionPlaceMap::default();
    let id = Uuid::new_v4();
    let first = flight(&map, id)?;
    map.forget(&id.to_string());
    assert_eq!(map.finish(id, first.token, Placement::Absent), None);
    let second = flight(&map, id)?;
    map.set(id.to_string(), 7);
    assert_eq!(map.finish(id, second.token, Placement::Unresolved), None);
    let ticket = map.invalidate(&[id.to_string()])[0].1;
    for i in 0..20_480 {
        map.set(Uuid::from_u128(i).to_string(), 19);
    }
    assert_eq!(map.len(), CAPACITY);
    assert!(map.resident_bytes() <= 384 * 1024);
    assert!(map.entries.shard(id).find(id).is_none());
    map.set(id.to_string(), 11);
    assert_eq!(map.finish(id, ticket, Placement::Absent), None);
    assert_eq!(map.get(&id.to_string()), Some(11));
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn deadline_and_negative_expiry_do_not_grant_a_project() -> anyhow::Result<()> {
    let map = SessionPlaceMap::default();
    let id = Uuid::new_v4();
    let key = id.to_string();
    assert_eq!(
        map.resolve(None, &key, Instant::now()).await,
        Placement::Unknown(Unknown::Timeout)
    );
    for (value, delay) in [
        (
            Placement::Unknown(Unknown::Unavailable),
            Duration::from_millis(250),
        ),
        (Placement::Absent, Duration::from_secs(1)),
        (Placement::Unresolved, Duration::from_secs(60)),
    ] {
        let read = flight(&map, id)?;
        assert!(map.finish(id, read.token, value).is_some());
        assert!(map.finish(id, read.token, Placement::Absent).is_none());
        assert_eq!(map.begin(id).err(), Some(value));
        assert_eq!(map.place(&key), None);
        tokio::time::advance(delay).await;
    }
    assert!(map.begin(id).is_ok());
    Ok(())
}

#[tokio::test]
async fn admission_and_relocation_win_over_late_publications() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = fx.project("repo").await?;
    let second = fx.project("repo/sub").await?;
    let root = fx.location(first, &fx.root("repo")).await?;
    let id = fx
        .located(&fx.root("repo/sub/src"), first, root, "git")
        .await?;
    let key = id.to_string();
    let map = fx.handle.session_place_map();
    let ticket = fx.handle.admission_ticket(id);
    let old = Admission {
        session_id: 1,
        project_id: first,
        canonical_project: Some(first),
        machine_uuid: Some(fx.machine),
        location_uuid: Some(root),
        root_path: None,
        resolution: "git".into(),
        created: false,
    };
    fx.handle.publish_admitted_place(&key, ticket, &old);
    assert_eq!(map.get(&key), Some(first));
    map.forget(&key);
    let pending = flight(&map, id)?;
    let before = fx.handle.session_projects_of(&[id]).await?;
    let stale = fx.handle.admission_ticket(id);
    let deeper = fx.location(second, &fx.root("repo/sub")).await?;
    fx.handle.place_session_at(id, deeper).await?;
    fx.handle.publish_admitted_place(&key, stale, &old);
    assert_eq!(
        map.finish(id, pending.token, projection::result(&before, id)),
        None
    );
    drop(pending);
    assert_eq!(
        map.place(&key),
        Some(RequestPlace {
            project_id: second,
            location_uuid: Some(deeper)
        })
    );
    let moved = fx
        .location_on(fx.other_machine, first, &fx.root("other"))
        .await?;
    sqlx::query("UPDATE sessions.sessions SET project_id=$2, machine_uuid=$3, location_uuid=$4 WHERE session_uuid=$1")
        .bind(id).bind(first).bind(fx.other_machine).bind(moved).execute(fx.handle.pool()).await?;
    let tickets = map.invalidate(std::slice::from_ref(&key));
    assert_eq!(map.get(&key), None);
    map.refresh(&fx.handle, &tickets).await?;
    assert_eq!(
        map.place(&key),
        Some(RequestPlace {
            project_id: first,
            location_uuid: Some(moved)
        })
    );
    let restarted = SessionPlaceMap::default();
    restarted.seed(&fx.handle).await?;
    assert_eq!(restarted.get(&key), None);
    assert_eq!(
        restarted
            .resolve(
                Some(&fx.handle),
                &key,
                Instant::now() + Duration::from_secs(2)
            )
            .await
            .place(),
        map.place(&key)
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn refresh_failure_is_unknown_until_recovery_and_merge() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let first = fx.project("old").await?;
    let next = fx.project("canonical").await?;
    let id = fx
        .session_on(Some(fx.machine), None, Some((first, None, "operator")))
        .await?;
    let unresolved = fx.unresolved("/missing").await?;
    let map = fx.handle.session_place_map();
    let key = id.to_string();
    map.seed(&fx.handle).await?;
    assert_eq!(map.get(&key), Some(first));
    assert_eq!(map.begin(unresolved).err(), Some(Placement::Unresolved));
    let broken = fx.second_handle(fx.machine).await?;
    broken.pool().close().await;
    let tickets = map.invalidate_all();
    assert!(map.refresh(&broken, &tickets).await.is_err());
    assert_eq!(map.get(&key), None);
    sqlx::query("UPDATE projects.projects SET merged_into_id=$2 WHERE id=$1")
        .bind(first)
        .bind(next)
        .execute(fx.handle.pool())
        .await?;
    map.refresh(&fx.handle, &tickets).await?;
    assert_eq!(map.get(&key), Some(next));
    let unresolved = Admission {
        session_id: 1,
        project_id: fx.sentinel,
        canonical_project: None,
        machine_uuid: Some(fx.machine),
        location_uuid: None,
        root_path: None,
        resolution: "unresolved".into(),
        created: false,
    };
    fx.handle
        .publish_admitted_place(&key, fx.handle.admission_ticket(id), &unresolved);
    assert_eq!(map.begin(id).err(), Some(Placement::Unresolved));
    fx.db.cleanup().await
}
