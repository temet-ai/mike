use super::*;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::{
    PersistError, PersistHandle,
    test_support::{TestDbHandle, acquire_ephemeral_db},
};
use uuid::Uuid;

struct World {
    db: TestDbHandle,
    handle: PersistHandle,
}

impl World {
    async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let handle = PersistHandle::connect(&db.database_url).await?;
        Ok(Self { db, handle })
    }

    async fn project(&self, name: &str) -> anyhow::Result<ProjectIdentity> {
        Ok(self
            .handle
            .knowledge()
            .define_knowledge_project(name, Uuid::new_v4())
            .await?)
    }

    async fn register(
        &self,
        project: &ProjectIdentity,
        machine: Uuid,
        root: &str,
    ) -> anyhow::Result<serde_json::Value> {
        crate::store::persistence::test_support::seed_machine(self.handle.pool(), machine).await?;
        Ok(self
            .handle
            .knowledge()
            .register_project_location(&LocationInput {
                project: project.project_uuid.to_string(),
                machine_uuid: machine,
                root_path: root.into(),
            })
            .await?)
    }

    async fn location(
        &self,
        project: &ProjectIdentity,
        machine: Uuid,
        root: &str,
    ) -> anyhow::Result<Uuid> {
        let row = self.register(project, machine, root).await?;
        Ok(serde_json::from_value(row["location_uuid"].clone())?)
    }

    async fn location_rows(&self, project: &ProjectIdentity) -> anyhow::Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM projects.locations WHERE project_id = $1")
                .bind(project.id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }
}

fn is_refused(result: anyhow::Result<serde_json::Value>) -> bool {
    matches!(
        result.map_err(|e| e.downcast::<PersistError>()),
        Err(Ok(PersistError::DataInvariant(_)))
    )
}

#[tokio::test]
async fn register_location_on_two_machines_gives_one_project_two_locations() -> anyhow::Result<()> {
    let world = World::boot().await?;
    let project = world.project("Portable").await?;
    let desktop = world
        .location(&project, Uuid::new_v4(), "/home/dev/app")
        .await?;
    let laptop = world
        .location(&project, Uuid::new_v4(), "/Users/dev/code/app")
        .await?;

    assert_ne!(desktop, laptop);
    assert_eq!(world.location_rows(&project).await?, 2);
    world.db.cleanup().await
}

#[tokio::test]
async fn register_location_repeated_is_idempotent() -> anyhow::Result<()> {
    let world = World::boot().await?;
    let project = world.project("Idempotent").await?;
    let machine = Uuid::new_v4();
    let first = world.location(&project, machine, "/work/app").await?;
    let again = world.location(&project, machine, "/work/app/").await?;

    assert_eq!(first, again);
    assert_eq!(world.location_rows(&project).await?, 1);
    world.db.cleanup().await
}

#[tokio::test]
async fn register_location_root_owned_by_another_project_is_refused() -> anyhow::Result<()> {
    let world = World::boot().await?;
    let owner = world.project("Owner").await?;
    let intruder = world.project("Intruder").await?;
    let machine = Uuid::new_v4();
    let location = world.location(&owner, machine, "/work/shared").await?;

    assert!(is_refused(
        world.register(&intruder, machine, "/work/shared").await
    ));
    assert_eq!(
        world.handle.project_for_location(location).await?.id,
        owner.id
    );
    assert_eq!(world.location_rows(&intruder).await?, 0);
    world.db.cleanup().await
}

#[tokio::test]
async fn register_location_in_a_temporary_folder_is_refused() -> anyhow::Result<()> {
    let world = World::boot().await?;
    let project = world.project("Scratch").await?;

    assert!(is_refused(
        world
            .register(&project, Uuid::new_v4(), "/tmp/clone/app")
            .await
    ));
    assert_eq!(world.location_rows(&project).await?, 0);
    world.db.cleanup().await
}
