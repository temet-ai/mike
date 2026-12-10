use sqlx::PgPool;
use uuid::Uuid;

use super::fixture::Fixture;

const RULES_FINAL: &str = include_str!("../migrations/20261219100002_rules_final_scope.sql");
const FLEETS_FINAL: &str = include_str!("../migrations/20261219100003_fleets_final_scope.sql");
const RUNS_FINAL: &str = include_str!("../migrations/20261219100004_runs_final_scope.sql");

async fn run_migration(pool: &PgPool, sql: &'static str) -> anyhow::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::raw_sql(sql).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn rule_row(pool: &PgPool, path: Option<&str>, project: Option<i64>) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO rules.rules (uuid, kind_id, value, action_id, source_id, project_path, project_id)
         SELECT gen_random_uuid(), k.id, 'stage-b-probe', a.id, s.id, $1, $2
           FROM rules.kinds k, rules.actions a, rules.sources s
          WHERE k.code = 'xml_tag' AND a.code = 'drop' AND s.code = 'ui'
         RETURNING uuid",
    )
    .bind(path)
    .bind(project)
    .fetch_one(pool)
    .await?)
}

struct RuleState {
    project_id: Option<i64>,
    deleted: bool,
    enabled: bool,
}

async fn rule_state(pool: &PgPool, rule: Uuid) -> anyhow::Result<RuleState> {
    let (project_id, deleted, enabled) = sqlx::query_as::<_, (Option<i64>, bool, bool)>(
        "SELECT project_id, deleted_at IS NOT NULL, enabled FROM rules.rules WHERE uuid = $1",
    )
    .bind(rule)
    .fetch_one(pool)
    .await?;
    Ok(RuleState {
        project_id,
        deleted,
        enabled,
    })
}

async fn retired_reason(pool: &PgPool, table: &str, key: &str) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT reason FROM projects.retired_scoped_rows WHERE table_name = $1 AND row_key = $2",
    )
    .bind(table)
    .bind(key)
    .fetch_optional(pool)
    .await?)
}

async fn legacy_rule(fx: &Fixture, path: Option<&str>) -> anyhow::Result<Uuid> {
    let pool = fx.handle.pool();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL mike.scope_writer = 'migration'")
        .execute(&mut *tx)
        .await?;
    let rule = sqlx::query_scalar(
        "INSERT INTO rules.rules (uuid, kind_id, value, action_id, source_id, project_path)
         SELECT gen_random_uuid(), k.id, 'stage-b-legacy', a.id, s.id, $1
           FROM rules.kinds k, rules.actions a, rules.sources s
          WHERE k.code = 'xml_tag' AND a.code = 'drop' AND s.code = 'ui'
         RETURNING uuid",
    )
    .bind(path)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(rule)
}

async fn legacy_fleet(fx: &Fixture, path: &str) -> anyhow::Result<Uuid> {
    let pool = fx.handle.pool();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL mike.scope_writer = 'migration'")
        .execute(&mut *tx)
        .await?;
    let fleet = sqlx::query_scalar(
        "INSERT INTO launch.fleets (slug, project_path) VALUES ($1, $2) RETURNING fleet_uuid",
    )
    .bind(format!("stage-b-{}", Uuid::new_v4().simple()))
    .bind(path)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(fleet)
}

async fn legacy_run(fx: &Fixture, path: &str) -> anyhow::Result<String> {
    let run_id = format!("stage-b-run-{}", Uuid::new_v4().simple());
    let pool = fx.handle.pool();
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL mike.scope_writer = 'migration'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO launch.runs (run_id, project_path, backend) VALUES ($1, $2, 'tmux')")
        .bind(&run_id)
        .bind(path)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(run_id)
}

async fn scope_of(
    pool: &PgPool,
    table: &str,
    key: &str,
) -> anyhow::Result<(Option<i64>, Option<Uuid>)> {
    let sql = match table {
        "launch.fleets" => {
            "SELECT project_id, location_uuid FROM launch.fleets WHERE fleet_uuid::text = $1"
        }
        _ => "SELECT project_id, location_uuid FROM launch.runs WHERE run_id = $1",
    };
    Ok(sqlx::query_as(sql).bind(key).fetch_one(pool).await?)
}

#[tokio::test]
async fn unmatched_rule_is_archived_and_retired_by_final_migration() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let rule = legacy_rule(&fx, Some(&fx.root("gone/repo"))).await?;

    run_migration(fx.handle.pool(), RULES_FINAL).await?;

    let state = rule_state(fx.handle.pool(), rule).await?;
    assert_eq!(state.project_id, None);
    assert!(state.deleted && !state.enabled);
    assert_eq!(
        retired_reason(fx.handle.pool(), "rules.rules", &rule.to_string()).await?,
        Some("unmatched".to_string())
    );
    Ok(())
}

#[tokio::test]
async fn global_rule_survives_final_migration() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let rule = legacy_rule(&fx, None).await?;

    run_migration(fx.handle.pool(), RULES_FINAL).await?;

    let state = rule_state(fx.handle.pool(), rule).await?;
    assert_eq!(state.project_id, None);
    assert!(
        !state.deleted && state.enabled,
        "a global rule is untouched"
    );
    assert_eq!(
        retired_reason(fx.handle.pool(), "rules.rules", &rule.to_string()).await?,
        None
    );
    Ok(())
}

#[tokio::test]
async fn rule_on_merged_project_is_repointed_to_target() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let target = fx.project("merge/target").await?;
    let merged = fx.project("merge/away").await?;
    let rule = rule_row(fx.handle.pool(), None, Some(merged)).await?;
    sqlx::query(
        "UPDATE projects.projects SET merged_into_id = $2, merged_at = now() WHERE id = $1",
    )
    .bind(merged)
    .bind(target)
    .execute(fx.handle.pool())
    .await?;

    run_migration(fx.handle.pool(), RULES_FINAL).await?;

    let state = rule_state(fx.handle.pool(), rule).await?;
    assert_eq!(state.project_id, Some(target));
    assert!(!state.deleted && state.enabled);
    Ok(())
}

#[tokio::test]
async fn unmatched_fleet_is_archived_and_kept_without_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let fleet = legacy_fleet(&fx, &fx.root("gone/fleet")).await?;

    run_migration(fx.handle.pool(), FLEETS_FINAL).await?;

    let key = fleet.to_string();
    assert_eq!(
        scope_of(fx.handle.pool(), "launch.fleets", &key).await?,
        (None, None)
    );
    assert_eq!(
        retired_reason(fx.handle.pool(), "launch.fleets", &key).await?,
        Some("unmatched".to_string())
    );
    Ok(())
}

#[tokio::test]
async fn unmatched_run_is_archived_and_kept_without_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let run = legacy_run(&fx, &fx.root("gone/run")).await?;

    run_migration(fx.handle.pool(), RUNS_FINAL).await?;

    assert_eq!(
        scope_of(fx.handle.pool(), "launch.runs", &run).await?,
        (None, None)
    );
    assert_eq!(
        retired_reason(fx.handle.pool(), "launch.runs", &run).await?,
        Some("unmatched".to_string())
    );
    Ok(())
}

#[tokio::test]
async fn measured_run_with_event_and_record_left_unresolved_keeps_both() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let run = legacy_run(&fx, &fx.root("gone/measured")).await?;
    let fleet = legacy_fleet(&fx, &fx.root("gone/measured")).await?;
    sqlx::query("INSERT INTO launch.fleet_events (run_id, kind) VALUES ($1, 'commit_landed')")
        .bind(&run)
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO launch.run_records (fleet_uuid, run_id, measure_version, started_at,
             seat_count, worker_count, working_minutes, waiting_minutes, reports,
             reports_answered, worker_tool_calls, worker_git_reads, cargo_commands,
             cargo_repeats_across_seats, questions_asked, questions_answered, forks,
             forks_waited, seats, mail_by_pair, tools_offered, tools_used)
         VALUES ($1, $2, 'v1', now(), 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                 '[]', '{}', '[]', '[]')",
    )
    .bind(fleet)
    .bind(&run)
    .execute(pool)
    .await?;

    run_migration(pool, RUNS_FINAL).await?;
    run_migration(pool, FLEETS_FINAL).await?;

    let (events, records): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM launch.fleet_events WHERE run_id = $1),
                (SELECT count(*) FROM launch.run_records WHERE run_id = $1)",
    )
    .bind(&run)
    .fetch_one(pool)
    .await?;
    assert_eq!((events, records), (1, 1));
    assert_eq!(scope_of(pool, "launch.runs", &run).await?, (None, None));
    Ok(())
}

#[tokio::test]
async fn old_binary_rule_with_unknown_path_is_retired_on_insert() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();

    let rule = rule_row(pool, Some(&fx.root("never/seen")), None).await?;

    let state = rule_state(pool, rule).await?;
    assert_eq!(state.project_id, None);
    assert!(state.deleted && !state.enabled);
    assert_eq!(
        retired_reason(pool, "rules.rules", &rule.to_string()).await?,
        Some("unmatched".to_string())
    );
    Ok(())
}

#[tokio::test]
async fn fleet_insert_without_path_fills_display_path() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let project = fx.project("fleet/home").await?;
    let root = fx.root("fleet/checkout");
    let location = fx.location(project, &root).await?;

    let (path, kept_project, kept_location): (String, Option<i64>, Option<Uuid>) = sqlx::query_as(
        "INSERT INTO launch.fleets (slug, project_id, location_uuid) VALUES ($1, $2, $3)
         RETURNING project_path, project_id, location_uuid",
    )
    .bind(format!("stage-b-{}", Uuid::new_v4().simple()))
    .bind(project)
    .bind(location)
    .fetch_one(pool)
    .await?;

    assert_eq!(path, root);
    assert_eq!(kept_project, Some(project));
    assert_eq!(kept_location, Some(location));

    let (unlocated,): (String,) = sqlx::query_as(
        "INSERT INTO launch.fleets (slug, project_id) VALUES ($1, $2) RETURNING project_path",
    )
    .bind(format!("stage-b-{}", Uuid::new_v4().simple()))
    .bind(project)
    .fetch_one(pool)
    .await?;
    assert_eq!(unlocated, fx.root("fleet/home"));
    Ok(())
}

#[tokio::test]
async fn session_is_automatic_reads_resolution_only() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let location = Some(Uuid::new_v4());
    let cases = [
        ("operator", location, false),
        ("operator", None, false),
        ("location", location, true),
        ("unresolved", None, true),
        ("git", None, true),
    ];
    for (resolution, place, expected) in cases {
        let automatic: bool = sqlx::query_scalar("SELECT projects.session_is_automatic($1, $2)")
            .bind(resolution)
            .bind(place)
            .fetch_one(fx.handle.pool())
            .await?;
        assert_eq!(automatic, expected, "{resolution} with {place:?}");
    }
    Ok(())
}
