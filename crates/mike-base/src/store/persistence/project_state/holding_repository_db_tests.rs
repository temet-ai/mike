use std::path::Path;

use uuid::Uuid;

use super::fixture::{Fixture, Placed};
use super::folder_db_tests::{Folder, counted, name_and_root, nowhere, row, stored_in};
use crate::workspace::git_repo_test_support::write_repository;

struct Holding {
    repository: Folder,
    site: Placed,
}

async fn repository_holding_a_site(fx: &Fixture) -> anyhow::Result<Holding> {
    let repository = Folder::holding("atlas", &[])?;
    let origin = format!("git@example.com:{}/atlas.git", repository.owner);
    write_repository(&repository.root, Some(&origin))?;
    let project_id = fx.project("site").await?;
    let location = fx.location(project_id, &repository.below("site")?).await?;
    Ok(Holding {
        repository,
        site: Placed {
            project_id,
            location: Some(location),
            resolution: "location".to_string(),
        },
    })
}

fn write_worktree(at: &Path, repository: &Path) -> std::io::Result<()> {
    let kept = repository.join(".git/worktrees/issue-1");
    std::fs::create_dir_all(&kept)?;
    std::fs::write(kept.join("HEAD"), "ref: refs/heads/issue-1\n")?;
    std::fs::write(kept.join("commondir"), "../..\n")?;
    std::fs::write(at.join(".git"), format!("gitdir: {}\n", kept.display()))
}

async fn started(fx: &Fixture, cwd: &str) -> anyhow::Result<Uuid> {
    let session = fx.unresolved(cwd).await?;
    fx.handle.place_session(session, cwd).await?;
    Ok(session)
}

#[tokio::test]
async fn session_in_a_repository_that_holds_another_projects_folder_belongs_to_the_repository()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = repository_holding_a_site(&fx).await?;
    let notes = atlas.repository.below("field notes of spring")?;

    let in_notes = started(&fx, &notes).await?;
    let in_site = started(&fx, &atlas.repository.below("site/pages")?).await?;

    let placed = fx.placed(in_notes).await?;
    assert_ne!(placed, nowhere(&fx));
    assert_eq!(
        name_and_root(&fx, &placed).await?,
        ("atlas".to_string(), atlas.repository.path())
    );
    assert_eq!(fx.placed(in_site).await?, atlas.site);

    let misplaced = fx
        .located(
            &notes,
            atlas.site.project_id,
            atlas.site.location.unwrap_or_default(),
            "location",
        )
        .await?;
    fx.handle.replace_local_sessions(true).await?;

    assert_eq!(fx.placed(in_notes).await?, placed);
    assert_eq!(fx.placed(in_site).await?, atlas.site);
    assert_eq!(fx.placed(misplaced).await?, placed);
    assert_eq!(fx.handle.stale_placements(fx.machine).await?, vec![]);
    assert_eq!(counted(&fx).await?, [row("located", "placed", 3)]);
    fx.db.cleanup().await
}

#[tokio::test]
async fn stored_session_in_a_repository_that_holds_another_projects_folder_is_placed_by_the_pass()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = repository_holding_a_site(&fx).await?;
    let at_root = started(&fx, &atlas.repository.path()).await?;
    let in_notes = stored_in(&fx, &atlas.repository.below("field notes of spring")?).await?;

    fx.handle.place_missed_sessions(None).await?;
    fx.handle.replace_local_sessions(true).await?;

    let placed = fx.placed(in_notes).await?;
    assert_ne!(placed, nowhere(&fx));
    assert_eq!(placed, fx.placed(at_root).await?);
    assert_eq!(
        fx.request_projects(in_notes).await?,
        vec![placed.project_id]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_in_a_worktree_of_another_repository_inside_it_belongs_to_that_repository()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = repository_holding_a_site(&fx).await?;
    let other = Folder::holding("api", &[])?;
    let origin = format!("git@example.com:{}/api.git", other.owner);
    write_repository(&other.root, Some(&origin))?;
    assert!(other.path().len() < atlas.repository.path().len());
    let in_atlas = started(&fx, &atlas.repository.path()).await?;
    let in_other = started(&fx, &other.path()).await?;
    let worktree = atlas.repository.below("trees/issue-1")?;
    write_worktree(Path::new(&worktree), &other.root)?;

    let in_worktree = started(&fx, &worktree).await?;

    let other = fx.placed(in_other).await?;
    assert_ne!(other.project_id, fx.placed(in_atlas).await?.project_id);
    assert_eq!(fx.placed(in_worktree).await?.project_id, other.project_id);
    fx.db.cleanup().await
}
