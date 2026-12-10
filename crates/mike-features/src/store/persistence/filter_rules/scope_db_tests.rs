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
async fn pathless_insert_keeps_writer_project_id() -> anyhow::Result<()> {
    let fx = ScopeFixture::new().await?;
    let project = fx.project("mike").await?;

    let rule = fx.plain_insert(Some(project)).await?;

    assert_eq!(fx.rule_project(rule).await?, Some(project));
    let loaded = fx.loaded(rule).await?;
    assert!(fires(&loaded, Some(project)));
    assert!(!fires(&loaded, None));
    drop(fx.db);
    Ok(())
}
