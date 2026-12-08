use uuid::Uuid;

use super::fixture::Fixture;
use super::select::Selection;

async fn select(fx: &Fixture, selector: &str) -> Result<i64, Selection> {
    fx.handle
        .select_project_id(selector, Some(fx.machine))
        .await
}

async fn select_ok(fx: &Fixture, selector: &str) -> anyhow::Result<i64> {
    select(fx, selector)
        .await
        .map_err(|error| anyhow::anyhow!("{selector}: {error}"))
}

async fn name(fx: &Fixture, project: i64, name: &str) -> anyhow::Result<()> {
    sqlx::query("UPDATE projects.projects SET custom_name = $2 WHERE id = $1")
        .bind(project)
        .bind(name)
        .execute(fx.handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn select_former_root_resolves_after_move() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("proj-moved").await?;
    let location = fx.location(project, &fx.root("sel/old")).await?;
    fx.handle
        .move_location(location, &fx.root("sel/new"))
        .await?;

    assert_eq!(select_ok(&fx, &fx.root("sel/old")).await?, project);
    assert_eq!(select_ok(&fx, &fx.root("sel/new")).await?, project);
    Ok(())
}

#[tokio::test]
async fn select_former_root_beats_enclosing_location() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let moved = fx.project("proj-a").await?;
    let enclosing = fx.project("proj-b").await?;
    fx.location(enclosing, &fx.root("enc/outer")).await?;
    let location = fx.location(moved, &fx.root("enc/outer/a-old")).await?;
    fx.handle
        .move_location(location, &fx.root("enc/elsewhere/a"))
        .await?;

    assert_eq!(select_ok(&fx, &fx.root("enc/outer/a-old")).await?, moved);
    assert_eq!(
        select_ok(&fx, &fx.root("enc/outer/other")).await?,
        enclosing
    );
    Ok(())
}

#[tokio::test]
async fn select_merged_source_path_and_name_resolve_to_target() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let source = fx.project("proj-source").await?;
    let target = fx.project("proj-target").await?;
    fx.location(source, &fx.root("merge/src")).await?;
    name(&fx, source, "merged-source").await?;
    sqlx::query("UPDATE projects.projects SET merged_into_id = $2 WHERE id = $1")
        .bind(source)
        .bind(target)
        .execute(fx.handle.pool())
        .await?;

    assert_eq!(select_ok(&fx, &fx.root("merge/src")).await?, target);
    assert_eq!(select_ok(&fx, &fx.root("merge/src/deeper")).await?, target);
    assert_eq!(select_ok(&fx, "merged-source").await?, target);
    assert_eq!(select_ok(&fx, &fx.root("proj-source")).await?, target);
    Ok(())
}

#[tokio::test]
async fn select_old_name_resolves_after_rename() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let project = fx.project("proj-renamed").await?;
    fx.handle
        .rename_project(&fx.root("proj-renamed"), Some(fx.machine), Some("alpha"))
        .await?;
    let renamed = fx
        .handle
        .rename_project("alpha", Some(fx.machine), Some("beta"))
        .await?;

    assert_eq!(renamed.id, project);
    assert_eq!(renamed.name, "beta");
    assert_eq!(select_ok(&fx, "alpha").await?, project);
    assert_eq!(select_ok(&fx, "beta").await?, project);
    Ok(())
}

#[tokio::test]
async fn select_same_former_name_on_two_projects_is_ambiguous() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let one = fx.project("proj-one").await?;
    let two = fx.project("proj-two").await?;
    name(&fx, one, "shared").await?;
    name(&fx, one, "one").await?;
    name(&fx, two, "shared").await?;
    name(&fx, two, "two").await?;

    match select(&fx, "shared").await {
        Err(Selection::Ambiguous { candidates }) => assert_eq!(candidates.len(), 2),
        other => anyhow::bail!("expected ambiguous, got {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn select_current_name_beats_other_projects_former_name() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let former = fx.project("proj-former").await?;
    let current = fx.project("proj-current").await?;
    name(&fx, former, "gamma").await?;
    name(&fx, former, "delta").await?;
    name(&fx, current, "gamma").await?;

    assert_eq!(select_ok(&fx, "gamma").await?, current);
    assert_eq!(select_ok(&fx, "delta").await?, former);
    Ok(())
}

#[tokio::test]
async fn select_legacy_display_token_path_and_uuid_give_same_project() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let uuid = Uuid::new_v4();
    let defined = fx
        .handle
        .define_knowledge_project("legacy-token", uuid)
        .await?;
    fx.location(defined.id, &fx.root("legacy/checkout")).await?;

    assert_eq!(select_ok(&fx, &format!("mike:{uuid}")).await?, defined.id);
    assert_eq!(
        select_ok(&fx, &fx.root("legacy/checkout")).await?,
        defined.id
    );
    assert_eq!(select_ok(&fx, &uuid.to_string()).await?, defined.id);
    assert_eq!(select_ok(&fx, "legacy-token").await?, defined.id);
    Ok(())
}

#[tokio::test]
async fn select_unknown_reports_near() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let mike = fx
        .handle
        .define_knowledge_project("mike", Uuid::new_v4())
        .await?;
    let artifacts = fx
        .handle
        .define_knowledge_project("mike-artifacts", Uuid::new_v4())
        .await?;
    fx.location(mike.id, &fx.root("near/mike")).await?;
    fx.location(artifacts.id, &fx.root("near/mike-artifacts"))
        .await?;

    match select(&fx, "mik").await {
        Err(Selection::Unknown { near }) => {
            assert!(near.contains(&"mike".to_string()), "{near:?}");
            assert!(near.contains(&"mike-artifacts".to_string()), "{near:?}");
        }
        other => anyhow::bail!("expected unknown, got {other:?}"),
    }
    assert_eq!(select_ok(&fx, "mike").await?, mike.id);
    assert_eq!(select_ok(&fx, "mike-artifacts").await?, artifacts.id);
    Ok(())
}
