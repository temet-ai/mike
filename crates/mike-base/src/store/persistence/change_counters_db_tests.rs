use std::time::Duration;

use sqlx::PgPool;

use super::test_support::acquire_ephemeral_db;

async fn store_lessons_after_session_projects(pool: &PgPool) -> anyhow::Result<()> {
    sqlx::raw_sql(
        "DO $$
         BEGIN
             WHILE (SELECT l.ctid < s.ctid
                      FROM memory.change_generations l, memory.change_generations s
                     WHERE l.name = 'lessons' AND s.name = 'session_projects')
             LOOP
                 UPDATE memory.change_generations SET generation = generation + 1
                  WHERE name = 'lessons';
             END LOOP;
         END $$",
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert_project_reading_the_counters_in_stored_order(pool: PgPool) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "SELECT set_config('enable_indexscan', 'off', true),
                set_config('enable_bitmapscan', 'off', true)",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
         VALUES ('/srv/counters-in-order', 'counters', now(), now())",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn wait_until_an_insert_waits(pool: &PgPool) -> anyhow::Result<()> {
    for _ in 0..500 {
        let waiting: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                             WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(pool)
        .await?;
        if waiting {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    anyhow::bail!("the project insert never waited on the held counter")
}

#[tokio::test]
async fn insert_that_moves_two_counters_locks_them_in_name_order() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = db.persist().await?;
    let pool = handle.pool().clone();
    store_lessons_after_session_projects(&pool).await?;
    let mut held = pool.begin().await?;
    sqlx::query("SELECT 1 FROM memory.change_generations WHERE name = 'lessons' FOR UPDATE")
        .execute(&mut *held)
        .await?;

    let inserting = tokio::spawn(insert_project_reading_the_counters_in_stored_order(
        pool.clone(),
    ));
    wait_until_an_insert_waits(&pool).await?;
    let still_free: Option<String> = sqlx::query_scalar(
        "SELECT name FROM memory.change_generations
          WHERE name = 'session_projects' FOR UPDATE SKIP LOCKED",
    )
    .fetch_optional(&pool)
    .await?;
    held.rollback().await?;
    inserting.await??;

    assert_eq!(still_free.as_deref(), Some("session_projects"));
    db.cleanup().await
}
