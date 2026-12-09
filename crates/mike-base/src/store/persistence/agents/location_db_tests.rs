use std::path::Path;

use uuid::Uuid;

use crate::agents::scanner::scan_dirs;
use crate::store::persistence::project_state::fixture::Fixture;

async fn agent_file(dir: &Path, name: &str) -> anyhow::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let body = format!("---\nname: {name}\ndescription: d\n---\nbody\n");
    tokio::fs::write(dir.join(format!("{name}.md")), body).await?;
    Ok(())
}

async fn location_of(fx: &Fixture, name: &str) -> anyhow::Result<Option<Uuid>> {
    Ok(
        sqlx::query_scalar("SELECT location_uuid FROM agents.agents WHERE name = $1")
            .bind(name)
            .fetch_one(fx.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn scan_dirs_ties_an_agent_to_the_location_that_holds_its_folder() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let tmp = tempfile::tempdir()?;
    let root = std::fs::canonicalize(tmp.path())?;
    let checkout = root.join("checkout");
    let project = fx.project("agents-located").await?;
    let location = fx.location(project, &checkout.to_string_lossy()).await?;
    let tag = Uuid::new_v4().simple().to_string();
    let (inside, outside) = (format!("located-{tag}"), format!("loose-{tag}"));
    agent_file(&checkout.join(".claude/agents"), &inside).await?;
    agent_file(&root.join("elsewhere/.claude/agents"), &outside).await?;

    scan_dirs(
        &fx.handle,
        &[
            checkout.join(".claude/agents"),
            root.join("elsewhere/.claude/agents"),
        ],
    )
    .await?;

    assert_eq!(location_of(&fx, &inside).await?, Some(location));
    assert_eq!(location_of(&fx, &outside).await?, None);
    Ok(())
}
