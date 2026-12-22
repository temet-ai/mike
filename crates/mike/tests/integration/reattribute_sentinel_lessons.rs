use crate::test_db;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_db::{TestDb, seed_project};

const MIGRATION_SQL: &str = include_str!(
    "../../../mike-base/src/store/persistence/migrations/20261231211400_reattribute_sentinel_lessons.sql"
);

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Repair {
    run: String,
    trigger: String,
    status: String,
    finished: bool,
    lesson_id: Option<i64>,
    lesson_text: String,
    project_id: Option<i64>,
    session_id: Option<i64>,
    outcome: String,
    stage_kept: Option<bool>,
}

async fn session_on(pool: &PgPool, project: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, now(), now()) RETURNING id",
    )
    .bind(project)
    .fetch_one(pool)
    .await?)
}

async fn lesson(pool: &PgPool, project: i64, session: i64, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, session_id, kind_id, text, stage_id)
         SELECT $1, $2, k.id, $3, s.id
           FROM memory.lesson_kinds k, memory.lesson_stages s
          WHERE k.code = 'correction' AND s.code = 'daily' RETURNING id",
    )
    .bind(project)
    .bind(session)
    .bind(text)
    .fetch_one(pool)
    .await?)
}

async fn project_of(pool: &PgPool, lesson: i64) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT project_id FROM memory.lessons WHERE id = $1")
            .bind(lesson)
            .fetch_one(pool)
            .await?,
    )
}

async fn repairs(pool: &PgPool) -> anyhow::Result<Vec<Repair>> {
    Ok(sqlx::query_as(
        "SELECT rk.code AS run, t.code AS trigger, st.code AS status,
                r.finished_at IS NOT NULL AS finished, a.lesson_id, a.lesson_text, a.project_id,
                a.session_id, oc.code AS outcome, a.before_stage_id = a.after_stage_id AS stage_kept
           FROM memory.consolidation_actions a
           JOIN memory.consolidation_action_kinds ak ON ak.id = a.action_kind_id
           JOIN memory.consolidation_outcomes oc ON oc.id = a.outcome_id
           JOIN memory.consolidation_runs r ON r.id = a.run_id
           JOIN memory.consolidation_run_kinds rk ON rk.id = r.run_kind_id
           JOIN memory.consolidation_triggers t ON t.id = r.trigger_id
           JOIN memory.consolidation_run_statuses st ON st.id = r.status_id
          WHERE ak.code = 'reattributed_project' ORDER BY a.id",
    )
    .fetch_all(pool)
    .await?)
}

async fn runs(pool: &PgPool) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM memory.consolidation_runs")
            .fetch_one(pool)
            .await?,
    )
}

#[tokio::test]
async fn reattribute_sentinel_lessons_moves_only_lessons_whose_session_has_a_project()
-> anyhow::Result<()> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let handle = test_db.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&handle.database_url)
        .await?;
    let sentinel: i64 = sqlx::query_scalar("SELECT projects.sentinel_id()")
        .fetch_one(&pool)
        .await?;
    let project = seed_project(&pool, "reattributed-project").await?;
    let other = seed_project(&pool, "other-project").await?;
    let placed = session_on(&pool, project).await?;
    let unplaced = session_on(&pool, sentinel).await?;
    let astray = lesson(&pool, sentinel, placed, "went astray").await?;
    let waiting = lesson(&pool, sentinel, unplaced, "no project yet").await?;
    let elsewhere = lesson(&pool, other, placed, "in a real project").await?;

    sqlx::raw_sql(MIGRATION_SQL).execute(&pool).await?;

    assert_eq!(project_of(&pool, astray).await?, project);
    assert_eq!(project_of(&pool, waiting).await?, sentinel);
    assert_eq!(project_of(&pool, elsewhere).await?, other);
    let expected = Repair {
        run: "project_repair".to_owned(),
        trigger: "manual".to_owned(),
        status: "completed".to_owned(),
        finished: true,
        lesson_id: Some(astray),
        lesson_text: "went astray".to_owned(),
        project_id: Some(project),
        session_id: Some(placed),
        outcome: "applied".to_owned(),
        stage_kept: Some(true),
    };
    assert_eq!(repairs(&pool).await?, vec![expected]);
    assert_eq!(runs(&pool).await?, 1);

    sqlx::raw_sql(MIGRATION_SQL).execute(&pool).await?;
    assert_eq!(repairs(&pool).await?.len(), 1);
    assert_eq!(runs(&pool).await?, 1);

    pool.close().await;
    handle.cleanup().await?;
    Ok(())
}
