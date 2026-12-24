use chrono::Utc;
use uuid::Uuid;

use super::super::snapshot::KeeperCache;
use super::super::supply::{Carrier, Supply, SupplyRequest, supply};
use super::refresh;
use crate::lesson_cache::supply_hold::supplies;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{TestDb, TestDbHandle, seed_machine};
use crate::store::persistence::work_threads::cards::NewCard;
use crate::store::persistence::work_threads::{CheckpointInput, MetaUpdate, StateFields};

struct Fixture {
    _db: TestDbHandle,
    handle: PersistHandle,
    project: i64,
    machine: Uuid,
    root: String,
    main: Uuid,
}

async fn fixture() -> anyhow::Result<Option<Fixture>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(None);
    };
    let db = factory.acquire().await?;
    let handle = db.persist().await?;
    let machine = seed_machine(handle.pool(), Uuid::new_v4()).await?;
    let project = handle
        .knowledge()
        .define_knowledge_project("thread folder tests", Uuid::new_v4())
        .await?
        .id;
    let root = format!("/srv/{}/atlas", machine.simple());
    let main = location(&handle, (project, machine), &root, None).await?;
    Ok(Some(Fixture {
        _db: db,
        handle,
        project,
        machine,
        root,
        main,
    }))
}

async fn location(
    handle: &PersistHandle,
    (project, machine): (i64, Uuid),
    root: &str,
    main: Option<Uuid>,
) -> anyhow::Result<Uuid> {
    Ok(sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, parent_location_uuid)
         VALUES ($1, $2, $3, $4) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(root)
    .bind(main)
    .fetch_one(handle.pool())
    .await?)
}

impl Fixture {
    async fn worktree(&self, root: &str) -> anyhow::Result<Uuid> {
        location(
            &self.handle,
            (self.project, self.machine),
            root,
            Some(self.main),
        )
        .await
    }

    async fn thread_worked_on_in(
        &self,
        slug: &str,
        cwd: Option<&str>,
        location: Uuid,
    ) -> anyhow::Result<()> {
        let session = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO sessions.sessions
                 (session_uuid, project_id, cwd, machine_uuid, location_uuid, project_resolution,
                  first_seen, last_seen)
             VALUES ($1, $2, $3, $4, $5, 'location', now(), now())",
        )
        .bind(session)
        .bind(self.project)
        .bind(cwd)
        .bind(self.machine)
        .bind(location)
        .execute(self.handle.pool())
        .await?;
        let thread_id = self
            .handle
            .launch()
            .checkpoint_work_thread(
                self.project,
                &CheckpointInput {
                    slug,
                    tldr: "worked on in one folder",
                    state: StateFields::default(),
                    session_uuid: Some(session),
                    commit_sha: None,
                    contribution: None,
                    meta: MetaUpdate {
                        title: Some(slug),
                        ..MetaUpdate::default()
                    },
                },
            )
            .await?
            .thread
            .id;
        self.handle
            .launch()
            .write_work_thread_cards(&[NewCard {
                thread_id,
                card: serde_json::json!({}),
                text: format!("card of {slug}"),
                stale_text: format!("stale card of {slug}"),
                content_hash: Uuid::new_v4().to_string(),
                refs: serde_json::json!([]),
                source_max_at: Utc::now(),
            }])
            .await?;
        Ok(())
    }

    async fn new_session_in(&self, cwd: &str, prompt: Option<&str>) -> anyhow::Result<Supply> {
        let cache = KeeperCache::default();
        anyhow::ensure!(refresh(&self.handle, &cache).await?, "no snapshot loaded");
        Ok(supply(
            &cache.load(),
            &SupplyRequest {
                session: Uuid::new_v4(),
                project_id: Some(self.project),
                prompt,
                cwd: Some(cwd),
                branch: None,
                recent: Vec::new(),
                carrier: Carrier::Proxy,
                now: Utc::now(),
                supplies: supplies("checkout"),
            },
        ))
    }
}

fn card(supply: &Supply) -> Option<&str> {
    supply.block.as_ref().map(|block| block.text.as_str())
}

#[tokio::test]
async fn thread_worked_on_in_the_projects_root_folder_gives_no_card_to_a_new_session_there()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    f.thread_worked_on_in("roof-repair", Some(&f.root), f.main)
        .await?;

    for prompt in [None, Some("continue")] {
        let supply = f.new_session_in(&f.root, prompt).await?;
        assert_eq!(card(&supply), None, "prompt {prompt:?}");
    }
    let named = f
        .new_session_in(&f.root, Some("where are we with roof-repair?"))
        .await?;
    assert!(card(&named).is_some_and(|text| text.contains("card of roof-repair")));

    let moved_to = f.worktree(&format!("{}-worktrees/gutter", f.root)).await?;
    f.thread_worked_on_in("gutter-repair", Some(&f.root), moved_to)
        .await?;
    let silent = f.new_session_in(&f.root, None).await?;
    assert_eq!(card(&silent), None, "its session has moved to a worktree");
    Ok(())
}

#[tokio::test]
async fn thread_worked_on_in_a_folder_below_the_root_gives_no_card_to_a_new_session_there()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let frontend = format!("{}/frontend", f.root);
    f.thread_worked_on_in("roof-repair", Some(&frontend), f.main)
        .await?;

    let supply = f.new_session_in(&frontend, None).await?;

    assert_eq!(card(&supply), None);
    Ok(())
}

#[tokio::test]
async fn thread_worked_on_in_its_own_worktree_gives_its_card_to_a_new_session_there()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let beside = format!("{}-roof", f.root);
    let location = f.worktree(&beside).await?;
    f.thread_worked_on_in("roof-repair", Some(&beside), location)
        .await?;
    f.thread_worked_on_in("chimney-repair", None, location)
        .await?;
    let inside = format!("{}/.temet/worktrees/gutter", f.root);
    f.thread_worked_on_in("gutter-repair", Some(&inside), f.main)
        .await?;

    let roof = f.new_session_in(&beside, None).await?;
    let gutter = f.new_session_in(&inside, None).await?;

    assert!(card(&roof).is_some_and(|text| text.contains("card of roof-repair")));
    assert!(card(&gutter).is_some_and(|text| text.contains("card of gutter-repair")));
    assert_eq!(card(&f.new_session_in(&f.root, None).await?), None);
    Ok(())
}
