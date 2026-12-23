use std::path::{Path, PathBuf};

use uuid::Uuid;

use super::fixture::{Fixture, Placed};
use super::locate::location_project;
use super::unresolved::BreakdownRow;
use crate::store::persistence::PersistHandle;
use crate::workspace::git_repo_test_support::write_repository;

pub(super) struct Folder {
    pub(super) root: PathBuf,
    pub(super) owner: String,
    _dir: tempfile::TempDir,
}

impl Folder {
    pub(super) fn holding(name: &str, repositories: &[&str]) -> anyhow::Result<Self> {
        let owner = Uuid::new_v4().simple().to_string();
        Self::within("/var/tmp", name, (&owner, repositories))
    }

    fn within(
        parent: &str,
        name: &str,
        (owner, repositories): (&str, &[&str]),
    ) -> anyhow::Result<Self> {
        let dir = tempfile::tempdir_in(parent)?;
        let folder = Self {
            root: dir.path().join(name),
            owner: owner.to_string(),
            _dir: dir,
        };
        folder.below("notes")?;
        for repository in repositories {
            folder.add(repository)?;
        }
        Ok(folder)
    }

    fn add(&self, repository: &str) -> anyhow::Result<()> {
        let origin = format!("git@example.com:{}/{repository}.git", self.owner);
        write_repository(&self.root.join(repository), Some(&origin))?;
        Ok(())
    }

    pub(super) fn path(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    pub(super) fn below(&self, relative: &str) -> anyhow::Result<String> {
        let path = self.root.join(relative);
        std::fs::create_dir_all(&path)?;
        Ok(path.to_string_lossy().into_owned())
    }
}

async fn started_in(fx: &Fixture, cwd: &str) -> anyhow::Result<Placed> {
    let session = fx.unresolved(cwd).await?;
    fx.handle.place_session(session, cwd).await?;
    fx.placed(session).await
}

async fn started_on(
    fx: &Fixture,
    (machine, handle): (Uuid, &PersistHandle),
    cwd: &str,
) -> anyhow::Result<Placed> {
    let session = fx.session_on(Some(machine), Some(cwd), None).await?;
    handle.place_session(session, cwd).await?;
    fx.placed(session).await
}

pub(super) fn nowhere(fx: &Fixture) -> Placed {
    Placed {
        project_id: fx.sentinel,
        location: None,
        resolution: "unresolved".to_string(),
    }
}

pub(super) async fn name_and_root(
    fx: &Fixture,
    placed: &Placed,
) -> anyhow::Result<(String, String)> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(p.custom_name, p.display_name), l.root_path
           FROM projects.projects p JOIN projects.locations l ON l.project_id = p.id
          WHERE p.id = $1 AND l.location_uuid = $2",
    )
    .bind(placed.project_id)
    .bind(placed.location)
    .fetch_one(fx.handle.pool())
    .await?)
}

pub(super) async fn stored_in(fx: &Fixture, cwd: &str) -> anyhow::Result<Uuid> {
    let session = fx.unresolved(cwd).await?;
    fx.requests(session, 2).await?;
    sqlx::query(
        "UPDATE sessions.sessions SET first_seen = now() - interval '1 hour'
          WHERE session_uuid = $1",
    )
    .bind(session)
    .execute(fx.handle.pool())
    .await?;
    Ok(session)
}

pub(super) fn row(bucket: &str, reason: &str, sessions: i64) -> BreakdownRow {
    BreakdownRow {
        bucket: bucket.to_string(),
        reason: reason.to_string(),
        sessions,
    }
}

pub(super) async fn counted(fx: &Fixture) -> anyhow::Result<Vec<BreakdownRow>> {
    let until = chrono::Utc::now() + chrono::Duration::minutes(1);
    let since = until - chrono::Duration::hours(1);
    Ok(fx
        .handle
        .session_breakdown(Some(fx.machine), since, until)
        .await?)
}

fn live_in(home: &Path) {
    unsafe { std::env::set_var("HOME", home) };
}

#[tokio::test]
async fn session_in_a_folder_of_two_repositories_belongs_to_a_project_for_the_folder()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;

    let in_folder = started_in(&fx, &atlas.path()).await?;
    let again = started_in(&fx, &format!("{}/", atlas.path())).await?;

    assert_ne!(in_folder, nowhere(&fx));
    assert_eq!(
        name_and_root(&fx, &in_folder).await?,
        ("atlas".to_string(), atlas.path())
    );
    assert_eq!(in_folder.resolution, "location");
    assert_eq!(again, in_folder);
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_below_a_folder_of_repositories_in_no_repository_stays_without_a_project()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;

    let before = started_in(&fx, &atlas.below("notes")?).await?;
    let in_folder = started_in(&fx, &atlas.path()).await?;
    let after = started_in(&fx, &atlas.below("notes/week-1")?).await?;
    let stored = stored_in(&fx, &atlas.below("notes")?).await?;
    fx.handle.place_missed_sessions(None).await?;

    assert_ne!(in_folder, nowhere(&fx));
    assert_eq!(before, nowhere(&fx));
    assert_eq!(after, nowhere(&fx));
    assert_eq!(fx.placed(stored).await?, nowhere(&fx));
    fx.db.cleanup().await
}

#[tokio::test]
async fn folder_of_repositories_with_a_location_keeps_it_for_the_sessions_below()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;
    let project = fx.project("atlas-before").await?;
    let location = fx.location(project, &atlas.path()).await?;

    let in_folder = started_in(&fx, &atlas.path()).await?;
    let below = started_in(&fx, &atlas.below("notes")?).await?;

    assert_eq!(in_folder.location, Some(location));
    assert_eq!(in_folder.project_id, project);
    assert_eq!(below, in_folder);
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_in_a_repository_of_the_folder_belongs_to_the_repository() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;
    write_repository(&atlas.root.join("drafts"), None)?;
    let in_folder = started_in(&fx, &atlas.path()).await?;
    started_in(&fx, &atlas.below("notes")?).await?;

    let in_api = started_in(&fx, &atlas.below("api/src")?).await?;
    let in_drafts = started_in(&fx, &atlas.below("drafts/one")?).await?;

    assert_eq!(
        name_and_root(&fx, &in_api).await?,
        ("api".to_string(), atlas.below("api")?)
    );
    assert_eq!(in_drafts, nowhere(&fx));
    assert_ne!(in_folder, nowhere(&fx));
    assert_ne!(in_folder.project_id, in_api.project_id);
    assert_eq!(fx.handle.stale_placements(fx.machine).await?, vec![]);
    assert_eq!(
        counted(&fx).await?,
        [row("located", "placed", 2), row("unresolved", "other", 2)]
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_in_a_folder_of_one_repository_stays_without_a_project_until_a_second_is_there()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let lone = Folder::holding("lone", &["api"])?;

    assert_eq!(started_in(&fx, &lone.path()).await?, nowhere(&fx));

    lone.add("web")?;
    assert_ne!(started_in(&fx, &lone.path()).await?, nowhere(&fx));
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_in_a_temporary_folder_of_repositories_stays_without_a_project()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let temporary = Folder::within("/tmp", "atlas", ("made-up", &["api", "web"]))?;
    let kept = Folder::holding("atlas", &["api", "web"])?;

    assert_eq!(started_in(&fx, &temporary.path()).await?, nowhere(&fx));
    assert_ne!(started_in(&fx, &kept.path()).await?, nowhere(&fx));
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_in_a_home_folder_of_repositories_gets_no_project_for_the_folder()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let home = Folder::holding("home", &["api", "web", "code/lone/docs"])?;
    write_repository(&home.root.join("desk/atlas/site"), None)?;
    write_repository(&home.root.join("desk/atlas/shop"), None)?;
    live_in(&home.root);
    started_in(&fx, &home.below("code/lone/docs")?).await?;

    let at_home = started_in(&fx, &home.path()).await?;
    let in_code = started_in(&fx, &home.below("code/lone")?).await?;
    let in_atlas = started_in(&fx, &home.below("desk/atlas")?).await?;
    let below_atlas = started_in(&fx, &home.below("desk/atlas/notes")?).await?;

    let machine_home: String =
        sqlx::query_scalar("SELECT project_path FROM projects.projects WHERE id = $1")
            .bind(at_home.project_id)
            .fetch_one(fx.handle.pool())
            .await?;
    assert_eq!(machine_home, format!("machine:{}", fx.machine));
    assert_eq!(in_code, nowhere(&fx));
    assert_eq!(
        name_and_root(&fx, &in_atlas).await?,
        ("atlas".to_string(), home.below("desk/atlas")?)
    );
    assert_eq!(below_atlas, at_home);
    fx.db.cleanup().await
}

#[tokio::test]
async fn same_repositories_in_a_folder_on_two_machines_give_one_project() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let there = fx.second_handle(fx.other_machine).await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;
    let copy = Folder::within("/var/tmp", "atlas-copy", (&atlas.owner, &["web", "api"]))?;
    let borealis = Folder::holding("atlas", &["docs", "site"])?;

    let on_this = started_on(&fx, (fx.machine, &fx.handle), &atlas.path()).await?;
    let on_other = started_on(&fx, (fx.other_machine, &there), &copy.path()).await?;
    let elsewhere = started_on(&fx, (fx.other_machine, &there), &borealis.path()).await?;

    assert_ne!(on_this, nowhere(&fx));
    assert_eq!(on_other.project_id, on_this.project_id);
    assert_ne!(on_other.location, on_this.location);
    assert_ne!(elsewhere, nowhere(&fx));
    assert_ne!(elsewhere.project_id, on_this.project_id);
    fx.db.cleanup().await
}

#[tokio::test]
async fn stored_session_in_a_folder_of_repositories_is_placed_by_the_pass() -> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;
    let lone = Folder::holding("lone", &["docs"])?;
    let in_folder = stored_in(&fx, &atlas.path()).await?;
    let in_lone = stored_in(&fx, &lone.path()).await?;

    fx.handle.place_missed_sessions(None).await?;

    let placed = fx.placed(in_folder).await?;
    assert_ne!(placed, nowhere(&fx));
    assert_eq!(
        name_and_root(&fx, &placed).await?,
        ("atlas".to_string(), atlas.path())
    );
    assert_eq!(
        fx.request_projects(in_folder).await?,
        vec![placed.project_id]
    );
    assert_eq!(fx.placed(in_lone).await?, nowhere(&fx));
    fx.db.cleanup().await
}

#[tokio::test]
async fn folder_of_repositories_that_becomes_a_repository_keeps_its_project() -> anyhow::Result<()>
{
    let fx = Fixture::shared().await?;
    let atlas = Folder::holding("atlas", &["api", "web"])?;
    let before = started_in(&fx, &atlas.path()).await?;
    let origin = format!("git@example.com:{}/atlas.git", atlas.owner);
    write_repository(&atlas.root, Some(&origin))?;

    let in_notes = started_in(&fx, &atlas.below("notes")?).await?;

    assert_ne!(before, nowhere(&fx));
    assert_eq!(in_notes, before);
    fx.db.cleanup().await
}

#[tokio::test]
async fn session_below_a_folder_of_repositories_in_a_home_folder_keeps_the_home_project()
-> anyhow::Result<()> {
    let fx = Fixture::shared().await?;
    let home = format!("/home/made-up-{}", fx.machine.simple());
    let at_home = fx
        .handle
        .ensure_home_location(fx.machine, &home)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no machine home location"))?;
    let home_project = location_project(fx.handle.pool(), at_home)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no project for the machine home"))?
        .project_id;
    let atlas = fx.project("home-atlas").await?;
    let origins = ["example.com/made-up/api".to_string()];
    fx.handle
        .add_location_holding(
            atlas,
            fx.machine,
            &format!("{home}/desk/atlas"),
            Some(&origins),
        )
        .await?;
    let below = format!("{home}/desk/atlas/notes");
    fx.located(&below, home_project, at_home, "location")
        .await?;

    assert_eq!(fx.handle.stale_placements(fx.machine).await?, vec![]);
    assert_eq!(
        counted(&fx).await?,
        [row("located", "placed_by_parent_or_home", 1)]
    );
    fx.db.cleanup().await
}
