use chrono::Utc;
use mike::filter::{FilterAction, FilterKind, FilterRule, RuleSource};
use mike::store::persistence::PersistHandle;
use mike::store::persistence::fleet::NewFleet;
use mike::store::persistence::fleet_repo::FleetPersist as _;
use mike::store::persistence::launch::NewRun;
use mike::store::persistence::launch_repo::LaunchPersist as _;
use mike::store::persistence::proxy_repo::ProxyPersist as _;
use mike::store::persistence::test_support::seed_fleet_folder;
use serde_json::json;
use sqlx::Row as _;
use uuid::Uuid;

use crate::test_db::TestDb;

const STAGE_A_LIST_FILTER_RULES: &str = r#"SELECT r.id, r.uuid, r.project_path, r.project_id
                   FROM rules.rules r
                   JOIN rules.kinds   k ON k.id = r.kind_id
                   LEFT JOIN projects.projects p ON p.id = r.project_id
                   JOIN rules.actions a ON a.id = r.action_id
                   JOIN rules.sources s ON s.id = r.source_id
                  WHERE r.deleted_at IS NULL
                  ORDER BY r.sort_order ASC, r.id ASC"#;

const STAGE_A_FIND_FLEET_BY_UUID: &str = "SELECT id, fleet_uuid, slug, project_path, project_id, location_uuid, state, definition, missing, run_id, start_report,
       created_by, created_at, updated_at, ready_at, started_at, finished_at
  FROM launch.fleets
 WHERE fleet_uuid = $1";

const STAGE_A_FIND_RUN: &str =
    "SELECT run_id, project_path, backend, workspace_ref, tab_ref, created_at, closed_at
  FROM launch.runs
 WHERE run_id = $1";

const DROP_PATH_COLUMNS: &str = "
DROP TRIGGER IF EXISTS trg_rules_reconcile_scope ON rules.rules;
DROP TRIGGER IF EXISTS trg_fleets_reconcile_scope ON launch.fleets;
DROP TRIGGER IF EXISTS trg_runs_reconcile_scope ON launch.runs;
ALTER TABLE rules.rules DROP COLUMN project_path CASCADE;
ALTER TABLE launch.fleets DROP COLUMN project_path CASCADE;
ALTER TABLE launch.runs DROP COLUMN project_path CASCADE;
";

fn rule(project: i64, project_uuid: Uuid) -> FilterRule {
    FilterRule {
        id: 0,
        uuid: Uuid::new_v4(),
        kind: FilterKind::TextSubstring,
        value: format!("stage-b-{}", Uuid::new_v4()),
        enabled: true,
        source: RuleSource::Ui,
        updated_at: Utc::now(),
        sort_order: 0,
        action: FilterAction::Drop,
        text: None,
        trigger_token: None,
        inject_text: None,
        project_path: None,
        project_id: Some(project),
        project_uuid: Some(project_uuid),
        style_override: false,
        title: None,
    }
}

fn new_run(run_id: &str, folder: Option<&str>) -> NewRun {
    NewRun {
        run_id: run_id.to_owned(),
        project_path: folder.map(str::to_owned),
        backend: "herdr".to_owned(),
        workspace_ref: Some("ws".to_owned()),
        tab_ref: None,
    }
}

fn new_fleet(folder: &str) -> NewFleet {
    NewFleet {
        slug: format!("stage-b-{}", Uuid::new_v4().simple()),
        project_path: folder.to_owned(),
        definition: json!({}),
        missing: json!([]),
        created_by: None,
    }
}

async fn project_uuid(handle: &PersistHandle, project: i64) -> anyhow::Result<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(project)
            .fetch_one(handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn scope_queries_run_with_path_columns_dropped() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let folder = format!("/srv/stage-b-{}", Uuid::new_v4().simple());
    let (project, location) = seed_fleet_folder(&handle, &folder).await?;
    let uuid = project_uuid(&handle, project).await?;
    sqlx::raw_sql(DROP_PATH_COLUMNS)
        .execute(handle.pool())
        .await?;

    let mut written = rule(project, uuid);
    let (id, sort_order) = handle.proxy().insert_filter_rule(&written).await?;
    written.id = id;
    written.sort_order = sort_order;
    written.title = Some("renamed".to_owned());
    assert!(handle.proxy().update_filter_rule(&written).await?);
    let listed = handle
        .proxy()
        .list_filter_rules()
        .await?
        .into_iter()
        .find(|r| r.id == id)
        .ok_or_else(|| anyhow::anyhow!("rule {id} not listed"))?;
    assert_eq!(listed.project_id, Some(project));
    assert_eq!(listed.project_path.as_deref(), Some(folder.as_str()));

    let run_id = format!("stage-b-run-{}", Uuid::new_v4().simple());
    handle
        .launch()
        .upsert_run(&new_run(&run_id, Some(&folder)))
        .await?;
    handle.launch().upsert_run(&new_run(&run_id, None)).await?;
    let run = handle
        .launch()
        .find_run(&run_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("run {run_id} missing"))?;
    assert_eq!(run.project_id, Some(project));
    assert_eq!(run.location_uuid, Some(location));

    let fleet = handle.fleet().insert_fleet(&new_fleet(&folder)).await?;
    let found = handle
        .fleet()
        .find_fleet(&fleet.fleet_uuid.to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("fleet missing"))?;
    assert_eq!(found.project_id, Some(project));
    assert_eq!(found.location_uuid, Some(location));
    handle
        .fleet()
        .set_fleet_state(fleet.fleet_uuid, "ready", None, None)
        .await?;
    let listed_fleets = handle.fleet().list_fleets_in_states(&["ready"]).await?;
    assert!(
        listed_fleets
            .iter()
            .any(|f| f.fleet_uuid == fleet.fleet_uuid)
    );
    assert!(
        handle
            .fleet()
            .list_fleet_headers(Some(project), 50)
            .await?
            .iter()
            .any(|f| f.fleet_uuid == fleet.fleet_uuid)
    );
    assert_eq!(
        handle.fleet().fleet_folder(&found).await?,
        folder,
        "the fleet's folder is its location's root"
    );
    handle.unresolved_scope_rows().await?;
    db.cleanup().await
}

#[tokio::test]
async fn scope_columns_transition_a_to_c() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let folder = format!("/srv/stage-b-{}", Uuid::new_v4().simple());
    let (project, location) = seed_fleet_folder(&handle, &folder).await?;
    let uuid = project_uuid(&handle, project).await?;

    let mut written = rule(project, uuid);
    let (rule_id, sort_order) = handle.proxy().insert_filter_rule(&written).await?;
    written.id = rule_id;
    written.sort_order = sort_order;
    written.title = Some("renamed".to_owned());
    assert!(handle.proxy().update_filter_rule(&written).await?);
    let (_, _, path, rule_project): (i64, Uuid, Option<String>, Option<i64>) =
        sqlx::query_as::<_, (i64, Uuid, Option<String>, Option<i64>)>(STAGE_A_LIST_FILTER_RULES)
            .fetch_all(handle.pool())
            .await?
            .into_iter()
            .find(|row| row.0 == rule_id)
            .ok_or_else(|| anyhow::anyhow!("stage A reader misses rule {rule_id}"))?;
    assert_eq!(rule_project, Some(project));
    assert_eq!(path.as_deref(), Some(folder.as_str()));
    let stage_a_global = rule_project.is_none() && path.is_none();
    assert!(!stage_a_global, "stage A must not read the rule as global");

    let run_id = format!("stage-b-run-{}", Uuid::new_v4().simple());
    handle
        .launch()
        .upsert_run(&new_run(&run_id, Some(&folder)))
        .await?;
    let stage_a_run = sqlx::query(STAGE_A_FIND_RUN)
        .bind(&run_id)
        .fetch_one(handle.pool())
        .await?;
    let run_path: Option<String> = stage_a_run.try_get("project_path")?;
    assert_eq!(run_path.as_deref(), Some(folder.as_str()));
    let (run_project, run_location): (Option<i64>, Option<Uuid>) =
        sqlx::query_as("SELECT project_id, location_uuid FROM launch.runs WHERE run_id = $1")
            .bind(&run_id)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!((run_project, run_location), (Some(project), Some(location)));

    let fleet = handle.fleet().insert_fleet(&new_fleet(&folder)).await?;
    let stage_a_fleet = sqlx::query(STAGE_A_FIND_FLEET_BY_UUID)
        .bind(fleet.fleet_uuid)
        .fetch_one(handle.pool())
        .await?;
    assert_eq!(stage_a_fleet.try_get::<String, _>("project_path")?, folder);
    assert_eq!(
        stage_a_fleet.try_get::<Option<i64>, _>("project_id")?,
        Some(project)
    );
    assert_eq!(
        stage_a_fleet.try_get::<Option<Uuid>, _>("location_uuid")?,
        Some(location)
    );
    let comms_project: Option<i64> = sqlx::query_scalar("SELECT mailbox.fleet_project_id($1)")
        .bind(fleet.fleet_uuid)
        .fetch_one(handle.pool())
        .await?;
    assert_eq!(
        comms_project,
        Some(project),
        "the fleet's comms thread opens in its project"
    );
    db.cleanup().await
}
