use std::sync::Arc;

use arc_swap::ArcSwap;
use uuid::Uuid;

use super::LessonSnapshot;
use super::refresh::refresh_lesson_cache_inner;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

async fn location_on(
    handle: &PersistHandle,
    machine: Uuid,
    project: i64,
    root: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations(project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .fetch_one(handle.pool())
    .await?)
}

async fn session_on(
    handle: &PersistHandle,
    machine: Uuid,
    project: i64,
    location: Uuid,
    cwd: &str,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, cwd, machine_uuid, location_uuid, project_resolution,
              first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, 'location', now(), now())
         RETURNING session_uuid",
    )
    .bind(project)
    .bind(cwd)
    .bind(machine)
    .bind(location)
    .fetch_one(handle.pool())
    .await?)
}

async fn lesson(handle: &PersistHandle, project_id: i64, text: &str) -> anyhow::Result<i64> {
    let row = handle
        .lessons()
        .create_lesson_with_topic(NewLessonWrite {
            project_id,
            kind: "convention",
            text,
            topic: None,
            source_turn_id: None,
            agent_id: None,
            session_db_id: None,
            request_id: None,
        })
        .await?;
    Ok(row.id)
}

fn ids(snapshot: &LessonSnapshot, project: Option<i64>) -> Vec<i64> {
    let mut ids: Vec<i64> = snapshot.for_project(project).iter().map(|l| l.id).collect();
    ids.sort_unstable();
    ids
}

#[tokio::test]
async fn lesson_snapshot_same_project_two_machines_same_lessons() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (omit, mac) = (Uuid::new_v4(), Uuid::new_v4());
    crate::store::persistence::test_support::seed_machine(handle.pool(), omit).await?;
    crate::store::persistence::test_support::seed_machine(handle.pool(), mac).await?;
    let tag = Uuid::new_v4().simple().to_string();
    let linux_root = format!("/mnt/data/projects/app-{tag}");
    let mac_root = format!("/Users/dev/projects/app-{tag}");
    let project = seed_project(handle.pool(), &linux_root).await?;
    let on_omit = location_on(&handle, omit, project, &linux_root).await?;
    let on_mac = location_on(&handle, mac, project, &mac_root).await?;
    let mut lessons = vec![
        lesson(&handle, project, "run the nightly before a release").await?,
        lesson(&handle, project, "deploy every machine after a merge").await?,
    ];
    lessons.sort_unstable();
    let linux_session = session_on(&handle, omit, project, on_omit, &linux_root).await?;
    let mac_session = session_on(&handle, mac, project, on_mac, &mac_root).await?;

    let cache = Arc::new(ArcSwap::from_pointee(LessonSnapshot::default()));
    refresh_lesson_cache_inner(&handle, &cache).await;
    let snapshot = cache.load_full();
    let placed = handle
        .session_projects_of(&[linux_session, mac_session])
        .await?;
    assert_eq!(placed.len(), 2);
    for (session, place) in placed {
        let project_id = place.map(|place| place.project_id);
        assert_eq!(
            project_id,
            Some(project),
            "session {session} lost its project"
        );
        assert_eq!(ids(&snapshot, project_id), lessons, "session {session}");
    }
    db.cleanup().await?;
    Ok(())
}
