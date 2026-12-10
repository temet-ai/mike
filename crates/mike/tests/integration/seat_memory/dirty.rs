use mike::store::persistence::PersistHandle;
use mike::store::persistence::launch_repo::LaunchPersist as _;
use mike::store::persistence::seat_memory::SeatMemoryScope;
use mike::store::test_support::{TestDb, TestDbHandle};
use serde_json::json;
use sqlx::PgPool;

use super::fixture::{LaunchSpec, event, launch, run, session};
use super::scenario::{Scenario, build};

struct Swept {
    db: TestDbHandle,
    handle: PersistHandle,
    scenario: Scenario,
}

async fn swept() -> anyhow::Result<Option<Swept>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire_isolated().await?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    let scenario = build(handle.pool()).await?;
    handle
        .launch()
        .refresh_seat_memory_items(SeatMemoryScope::AllProjects)
        .await?;
    Ok(Some(Swept {
        db,
        handle,
        scenario,
    }))
}

async fn dirty(pool: &PgPool) -> anyhow::Result<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT project_id FROM memory.seat_memory_dirty ORDER BY project_id")
            .fetch_all(pool)
            .await?,
    )
}

async fn items_with(pool: &PgPool, project_id: i64, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM memory.seat_memory_items WHERE project_id = $1 AND text = $2",
    )
    .bind(project_id)
    .bind(text)
    .fetch_one(pool)
    .await?)
}

async fn stray_item(pool: &PgPool, project_id: i64, session_uuid: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.seat_memory_items
            (project_id, item_kind, source_ref, session_uuid, author, text, repeat_count,
             report_filed, verdict_accepted)
         VALUES ($1, 'seat_brief', 'launch:0', $2::text::uuid, 'coordinator', 'SM-STRAY', 1,
                 false, false)",
    )
    .bind(project_id)
    .bind(session_uuid)
    .execute(pool)
    .await?;
    Ok(())
}

async fn launch_in_new_run(pool: &PgPool, project_id: i64, brief: &str) -> anyhow::Result<()> {
    let gated = run(pool).await?;
    event(pool, &gated, None, Some("T1"), "report_filed", &json!({})).await?;
    let seat = session(pool, project_id).await?;
    let spec = LaunchSpec {
        run: Some(&gated),
        seat: "worker-dirty",
        brief,
        result: "success",
    };
    launch(pool, &seat, &spec).await
}

async fn finish(fx: Swept) -> anyhow::Result<()> {
    fx.handle.pool().close().await;
    fx.db.cleanup().await
}

#[tokio::test]
async fn seat_memory_mail_between_sessions_never_launched_marks_nothing() -> anyhow::Result<()> {
    let Some(fx) = swept().await? else {
        return Ok(());
    };
    let pool = fx.handle.pool();
    assert!(dirty(pool).await?.is_empty());
    let before = fx.handle.launch().seat_memory_generation().await?;
    let from = session(pool, fx.scenario.project_id).await?;
    let to = session(pool, fx.scenario.project_id).await?;
    sqlx::query(
        "INSERT INTO mailbox.messages (message_uuid, to_session_id, from_session_id, body)
         VALUES (gen_random_uuid(), $1, $2, 'SM-NOT-SEAT-MAIL')",
    )
    .bind(to.session_id)
    .bind(from.session_id)
    .execute(pool)
    .await?;
    assert!(dirty(pool).await?.is_empty());
    assert_eq!(fx.handle.launch().seat_memory_generation().await?, before);
    finish(fx).await
}

#[tokio::test]
async fn seat_memory_mail_to_a_fleet_seat_marks_its_project() -> anyhow::Result<()> {
    let Some(fx) = swept().await? else {
        return Ok(());
    };
    let pool = fx.handle.pool();
    let before = fx.handle.launch().seat_memory_generation().await?;
    let from = session(pool, fx.scenario.other_project_id).await?;
    sqlx::query(
        "INSERT INTO mailbox.messages (message_uuid, to_session_id, from_session_id, body)
         VALUES (gen_random_uuid(), $1, $2, 'SM-SEAT-MAIL')",
    )
    .bind(fx.scenario.worker.session_id)
    .bind(from.session_id)
    .execute(pool)
    .await?;
    assert_eq!(dirty(pool).await?, [fx.scenario.project_id]);
    assert!(fx.handle.launch().seat_memory_generation().await? > before);
    finish(fx).await
}

#[tokio::test]
async fn seat_memory_dirty_refresh_rebuilds_only_the_launched_project() -> anyhow::Result<()> {
    let Some(fx) = swept().await? else {
        return Ok(());
    };
    let pool = fx.handle.pool();
    let (project, other) = (fx.scenario.project_id, fx.scenario.other_project_id);
    stray_item(pool, project, &fx.scenario.worker.session_uuid).await?;
    let before = fx.handle.launch().seat_memory_generation().await?;
    launch_in_new_run(pool, other, "SM-DIRTY-BRIEF").await?;
    assert_eq!(dirty(pool).await?, [other]);
    assert!(fx.handle.launch().seat_memory_generation().await? > before);

    let pass = fx
        .handle
        .launch()
        .refresh_seat_memory_items(SeatMemoryScope::DirtyProjects)
        .await?;
    assert_eq!((pass.written, pass.removed), (1, 0), "{pass:?}");
    assert_eq!(items_with(pool, other, "SM-DIRTY-BRIEF").await?, 1);
    assert_eq!(items_with(pool, project, "SM-STRAY").await?, 1);
    assert!(dirty(pool).await?.is_empty());

    let sweep = fx
        .handle
        .launch()
        .refresh_seat_memory_items(SeatMemoryScope::AllProjects)
        .await?;
    assert_eq!((sweep.written, sweep.removed), (0, 1), "{sweep:?}");
    assert_eq!(items_with(pool, project, "SM-STRAY").await?, 0);
    finish(fx).await
}
