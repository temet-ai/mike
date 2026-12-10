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
use uuid::Uuid;

use crate::test_db::TestDb;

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
    let folder = format!("/srv/stage-c-{}", Uuid::new_v4().simple());
    let (project, location) = seed_fleet_folder(&handle, &folder).await?;
    let uuid = project_uuid(&handle, project).await?;

    let mut written = rule(project, uuid);
    let (rule_id, sort_order) = handle.proxy().insert_filter_rule(&written).await?;
    written.id = rule_id;
    written.sort_order = sort_order;
    written.title = Some("renamed".to_owned());
    assert!(handle.proxy().update_filter_rule(&written).await?);
    let rule_project: Option<i64> =
        sqlx::query_scalar("SELECT project_id FROM rules.rules WHERE id = $1")
            .bind(rule_id)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!(rule_project, Some(project));

    let run_id = format!("stage-c-run-{}", Uuid::new_v4().simple());
    handle
        .launch()
        .upsert_run(&new_run(&run_id, Some(&folder)))
        .await?;
    let (run_project, run_location): (Option<i64>, Option<Uuid>) =
        sqlx::query_as("SELECT project_id, location_uuid FROM launch.runs WHERE run_id = $1")
            .bind(&run_id)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!((run_project, run_location), (Some(project), Some(location)));

    let fleet = handle.fleet().insert_fleet(&new_fleet(&folder)).await?;
    let (fleet_project, fleet_location): (Option<i64>, Option<Uuid>) =
        sqlx::query_as("SELECT project_id, location_uuid FROM launch.fleets WHERE fleet_uuid = $1")
            .bind(fleet.fleet_uuid)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!(
        (fleet_project, fleet_location),
        (Some(project), Some(location))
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

#[tokio::test]
async fn dropped_scope_columns_named_by_no_function() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = db.persist().await?;
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT table_schema || '.' || table_name FROM information_schema.columns
          WHERE column_name = 'project_path'
            AND table_schema || '.' || table_name IN ('rules.rules', 'launch.fleets', 'launch.runs')",
    )
    .fetch_all(handle.pool())
    .await?;
    assert!(columns.is_empty(), "path columns remain: {columns:?}");
    let functions: Vec<String> = sqlx::query_scalar(
        "SELECT n.nspname || '.' || p.proname
           FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
          WHERE n.nspname NOT IN ('pg_catalog', 'information_schema')
            AND p.prosrc ~ 'project_path'
            AND p.prosrc ~ '(rules\\.rules|launch\\.fleets|launch\\.runs)'",
    )
    .fetch_all(handle.pool())
    .await?;
    assert!(
        functions.is_empty(),
        "functions still name a dropped column: {functions:?}"
    );

    let folder = format!("/srv/stage-c-{}", Uuid::new_v4().simple());
    let (project, location) = seed_fleet_folder(&handle, &folder).await?;
    let fleet: Uuid = sqlx::query_scalar(
        "INSERT INTO launch.fleets (slug, project_id, location_uuid) VALUES ($1, $2, $3)
         RETURNING fleet_uuid",
    )
    .bind(format!("stage-c-{}", Uuid::new_v4().simple()))
    .bind(project)
    .bind(location)
    .fetch_one(handle.pool())
    .await?;
    let comms_project: Option<i64> = sqlx::query_scalar("SELECT mailbox.fleet_project_id($1)")
        .bind(fleet)
        .fetch_one(handle.pool())
        .await?;
    assert_eq!(comms_project, Some(project));
    db.cleanup().await
}
