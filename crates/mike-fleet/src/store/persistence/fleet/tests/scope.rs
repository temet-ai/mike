use crate::store::persistence::fleet_repo::FleetPersist as _;
use sqlx::PgPool;
use uuid::Uuid;

use super::{Fixture, fixture, new_fleet};
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::test_support::seed_project;

struct Host {
    f: Fixture,
    machine: Uuid,
    base: String,
}

async fn host() -> anyhow::Result<Option<Host>> {
    let Some(f) = fixture().await? else {
        return Ok(None);
    };
    let machine = Uuid::new_v4();
    crate::store::persistence::test_support::seed_machine(f.handle.pool(), machine).await?;
    f.handle.set_host_machine(machine);
    let base = format!("/srv/fleet-scope-{}", machine.simple());
    Ok(Some(Host { f, machine, base }))
}

impl Host {
    fn pool(&self) -> &PgPool {
        self.f.handle.pool()
    }

    fn root(&self, rel: &str) -> String {
        format!("{}/{rel}", self.base)
    }

    async fn location(&self, project: i64, root: &str) -> anyhow::Result<Uuid> {
        Ok(sqlx::query_scalar(
            "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
             VALUES ($1, $2, $3, now()) RETURNING location_uuid",
        )
        .bind(project)
        .bind(self.machine)
        .bind(root)
        .fetch_one(self.pool())
        .await?)
    }

    async fn located_project(&self, rel: &str) -> anyhow::Result<(i64, Uuid)> {
        let root = self.root(rel);
        let project = seed_project(self.pool(), &root).await?;
        let location = self.location(project, &root).await?;
        Ok((project, location))
    }

    async fn commit_folder(&self, row: &FleetRow) -> anyhow::Result<String> {
        Ok(self
            .f
            .handle
            .fleet()
            .repo_folder(row, &row.display_path)
            .await?)
    }
}

#[tokio::test]
async fn fleet_with_no_project_id_is_not_any_project() -> anyhow::Result<()> {
    let Some(h) = host().await? else {
        return Ok(());
    };
    let (project, _) = h.located_project("app").await?;
    let stray = format!("/srv/no-such-checkout-{}/repo", Uuid::new_v4().simple());
    let refused =
        h.f.handle
            .fleet()
            .insert_fleet(&new_fleet("stray", &stray))
            .await;
    let Err(refusal) = refused else {
        anyhow::bail!("a fleet at {stray} was defined, though it is no location and no checkout");
    };
    assert!(refusal.to_string().contains(&stray), "{refusal}");
    let unplaced: Uuid = sqlx::query_scalar(
        "INSERT INTO launch.fleets (slug) VALUES ('stray-unplaced') RETURNING fleet_uuid",
    )
    .fetch_one(h.pool())
    .await?;
    let listed =
        h.f.handle
            .fleet()
            .list_fleet_headers(Some(project), 50)
            .await?;
    assert!(listed.iter().all(|fleet| fleet.fleet_uuid != unplaced));
    let in_any: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM launch.fleets WHERE fleet_uuid = $1 AND project_id IS NOT NULL",
    )
    .bind(unplaced)
    .fetch_one(h.pool())
    .await?;
    assert_eq!(in_any, 0);
    h.f.db.cleanup().await
}

#[tokio::test]
async fn fleet_commit_runs_in_its_own_worktree_of_two() -> anyhow::Result<()> {
    let Some(h) = host().await? else {
        return Ok(());
    };
    let (project, _) = h.located_project("app").await?;
    let (wt_a, wt_b) = (h.root("app-wt-a"), h.root("app-wt-b"));
    let location_a = h.location(project, &wt_a).await?;
    let location_b = h.location(project, &wt_b).await?;
    let fleets = h.f.handle.fleet();
    let fleet_a = fleets.insert_fleet(&new_fleet("wt-a", &wt_a)).await?;
    let fleet_b = fleets.insert_fleet(&new_fleet("wt-b", &wt_b)).await?;
    assert_eq!(
        (fleet_a.project_id, fleet_b.project_id),
        (Some(project), Some(project))
    );
    assert_eq!(fleet_a.location_uuid, Some(location_a));
    assert_eq!(fleet_b.location_uuid, Some(location_b));
    assert_eq!(h.commit_folder(&fleet_a).await?, wt_a);
    assert_eq!(h.commit_folder(&fleet_b).await?, wt_b);
    let moved = h.root("app-wt-a-moved");
    sqlx::query("UPDATE projects.locations SET root_path = $2 WHERE location_uuid = $1")
        .bind(location_a)
        .bind(&moved)
        .execute(h.pool())
        .await?;
    assert_eq!(h.commit_folder(&fleet_a).await?, moved);
    assert_eq!(h.commit_folder(&fleet_b).await?, wt_b);
    h.f.db.cleanup().await
}

#[tokio::test]
async fn fleet_thread_project_comes_from_fleet_project_id() -> anyhow::Result<()> {
    let Some(h) = host().await? else {
        return Ok(());
    };
    let (own, _) = h.located_project("own").await?;
    seed_project(h.pool(), &h.root("other")).await?;
    let fleet: Uuid = sqlx::query_scalar(
        "INSERT INTO launch.fleets (slug, project_id) VALUES ('thread', $1) RETURNING fleet_uuid",
    )
    .bind(own)
    .fetch_one(h.pool())
    .await?;
    let project: Option<i64> = sqlx::query_scalar("SELECT mailbox.fleet_project_id($1)")
        .bind(fleet)
        .fetch_one(h.pool())
        .await?;
    assert_eq!(project, Some(own));
    h.f.db.cleanup().await
}
