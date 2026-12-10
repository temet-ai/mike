use uuid::Uuid;

use super::scope_fixture::{BODY, ScopeFixture, fires};
use crate::filter::service::FilterRuleCreateInput;
use crate::filter::{FilterOutcome, apply_request_filter};

fn create_input(project: Option<String>) -> FilterRuleCreateInput {
    FilterRuleCreateInput {
        kind: "xml_tag".to_owned(),
        value: "scope-probe".to_owned(),
        action: "drop".to_owned(),
        text: None,
        trigger_token: None,
        inject_text: None,
        enabled: true,
        project,
        style_override: false,
        title: None,
    }
}

async fn mac_session_project(
    fx: &ScopeFixture,
    project: i64,
    location: Uuid,
    cwd: &str,
) -> anyhow::Result<Option<i64>> {
    let session: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, cwd, machine_uuid, location_uuid, project_resolution,
              first_seen, last_seen)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, 'location', now(), now())
         RETURNING session_uuid",
    )
    .bind(project)
    .bind(cwd)
    .bind(fx.mac)
    .bind(location)
    .fetch_one(fx.handle.pool())
    .await?;
    let placed = fx.handle.session_projects_of(&[session]).await?;
    Ok(placed
        .into_iter()
        .find_map(|(s, p)| (s == session).then_some(p).flatten().map(|p| p.project_id)))
}

#[tokio::test]
async fn filter_rule_scope_matches_same_project_on_other_machine() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let project = fx.project("mike").await?;
    let other = fx.project("other").await?;
    fx.location(fx.omit, project, &fx.root("mike")).await?;
    let mac_location = fx.location(fx.mac, project, &fx.mac_root("mike")).await?;
    let (service, config) = fx.service().await?;

    let created = service.create(create_input(Some(fx.root("mike")))).await?;
    assert_eq!(created.rule.project_id, Some(project));
    assert!(created.rule.project_uuid.is_some());

    let request_project =
        mac_session_project(&fx, project, mac_location, &fx.mac_root("mike/crates")).await?;
    assert_eq!(request_project, Some(project));
    let cfg = config.load_full();
    assert!(matches!(
        apply_request_filter(BODY, &cfg, request_project),
        FilterOutcome::Rewrote { .. }
    ));
    assert!(matches!(
        apply_request_filter(BODY, &cfg, Some(other)),
        FilterOutcome::Unchanged
    ));
    drop(fx.db);
    Ok(())
}

#[tokio::test]
async fn filter_rule_with_path_only_is_not_global() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let rule = fx.legacy_rule(Some(&fx.root("nowhere"))).await?;
    assert_eq!(fx.rule_project(rule).await?, None);

    assert!(
        fx.loaded(rule).await.is_err(),
        "a path-only rule is retired on insert, never loaded as global"
    );
    let (_service, config) = fx.service().await?;
    assert!(matches!(
        apply_request_filter(BODY, &config.load_full(), None),
        FilterOutcome::Unchanged
    ));
    drop(fx.db);
    Ok(())
}

#[tokio::test]
async fn legacy_rule_insert_after_backfill_gets_project_id() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let project = fx.project("mike").await?;
    fx.location(fx.omit, project, &fx.root("mike")).await?;

    let rule = fx.legacy_rule(Some(&fx.root("mike"))).await?;

    assert_eq!(fx.rule_project(rule).await?, Some(project));
    assert!(fires(&fx.loaded(rule).await?, Some(project)));
    drop(fx.db);
    Ok(())
}

#[tokio::test]
async fn legacy_rule_path_change_reresolves_backfilled_id() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let first = fx.project("mike").await?;
    let second = fx.project("gg").await?;
    fx.location(fx.omit, first, &fx.root("mike")).await?;
    fx.location(fx.omit, second, &fx.root("gg")).await?;
    let rule = fx.legacy_rule(Some(&fx.root("mike"))).await?;
    assert_eq!(fx.rule_project(rule).await?, Some(first));

    sqlx::query("UPDATE rules.rules SET project_path = $2 WHERE id = $1")
        .bind(rule)
        .bind(fx.root("gg"))
        .execute(fx.handle.pool())
        .await?;

    assert_eq!(fx.rule_project(rule).await?, Some(second));
    drop(fx.db);
    Ok(())
}

#[tokio::test]
async fn legacy_rule_ambiguous_path_is_retired_not_global() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let first = fx.project("mike").await?;
    let second = fx.project("gg").await?;
    let shared = fx.root("shared");
    fx.location(fx.omit, first, &shared).await?;
    fx.location(fx.mac, second, &shared).await?;

    let rule = fx.legacy_rule(Some(&shared)).await?;

    assert_eq!(fx.rule_project(rule).await?, None);
    let (deleted, enabled): (bool, bool) =
        sqlx::query_as("SELECT deleted_at IS NOT NULL, enabled FROM rules.rules WHERE id = $1")
            .bind(rule)
            .fetch_one(fx.handle.pool())
            .await?;
    assert!(
        deleted && !enabled,
        "a rule naming no single project is retired"
    );
    let reason: Option<String> = sqlx::query_scalar(
        "SELECT x.reason FROM projects.retired_scoped_rows x
           JOIN rules.rules r ON x.table_name = 'rules.rules' AND x.row_key = r.uuid::text
          WHERE r.id = $1",
    )
    .bind(rule)
    .fetch_optional(fx.handle.pool())
    .await?;
    assert_eq!(reason.as_deref(), Some("ambiguous"));
    assert!(
        fx.loaded(rule).await.is_err(),
        "a retired rule is never loaded as global"
    );
    drop(fx.db);
    Ok(())
}

#[tokio::test]
async fn pathless_insert_keeps_writer_project_id() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let project = fx.project("mike").await?;

    let rule = fx.plain_insert(None, Some(project)).await?;

    assert_eq!(fx.rule_project(rule).await?, Some(project));
    let loaded = fx.loaded(rule).await?;
    assert!(fires(&loaded, Some(project)));
    assert!(!fires(&loaded, None));
    drop(fx.db);
    Ok(())
}
