use std::time::Duration;

use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::extract::signals::session_project;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::refresh::PROJECT_LOCATIONS;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

const WAIT: Duration = Duration::from_secs(5);

struct Seeded {
    db: TestDbHandle,
    seed: PersistHandle,
    machine: Uuid,
    tag: String,
}

impl Seeded {
    async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let seed = db.persist().await?;
        let machine = crate::machine_identity::load_default().await?.machine_uuid;
        crate::store::persistence::test_support::seed_machine(seed.pool(), machine).await?;
        Ok(Self {
            db,
            seed,
            machine,
            tag: Uuid::new_v4().simple().to_string(),
        })
    }

    fn root(&self, rel: &str) -> String {
        format!("/srv/ps-{}/{rel}", self.tag)
    }

    async fn project(&self, rel: &str) -> anyhow::Result<i64> {
        seed_project(self.seed.pool(), &self.root(rel)).await
    }

    async fn location(&self, project: i64, rel: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO projects.locations(project_id, machine_uuid, root_path, replacement_done_at)
             VALUES ($1, $2, $3, now())",
        )
        .bind(project)
        .bind(self.machine)
        .bind(self.root(rel))
        .execute(self.seed.pool())
        .await?;
        Ok(())
    }

    async fn session(&self, project: i64, days_ago: i32) -> anyhow::Result<String> {
        let session: Uuid = sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                 (session_uuid, project_id, machine_uuid, project_resolution, first_seen, last_seen)
             VALUES (gen_random_uuid(), $1, $2, 'operator',
                     now() - make_interval(days => $3), now() - make_interval(days => $3))
             RETURNING session_uuid",
        )
        .bind(project)
        .bind(self.machine)
        .bind(days_ago)
        .fetch_one(self.seed.pool())
        .await?;
        Ok(session.to_string())
    }

    async fn boot(&self) -> anyhow::Result<AppState> {
        let config = ProxyConfig::try_parse_from([
            "mike",
            "--upstream-url",
            "https://api.anthropic.com",
            "--proxy-listen-addr",
            "127.0.0.1:0",
            "--inspect-listen-addr",
            "127.0.0.1:0",
            "--persist-enabled",
            "1",
            "--database-url",
            &self.db.database_url,
        ])?;
        AppState::new(config).await
    }
}

async fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !done() {
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}

fn persist(state: &AppState) -> anyhow::Result<PersistHandle> {
    state
        .persist()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("persist_enabled config must yield a PersistHandle"))
}

#[tokio::test]
async fn continuation_31_days_later_gets_session_project() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("mike").await?;
    let session = seeded.session(project, 31).await?;
    let state = seeded.boot().await?;

    persist(&state)?.pool().close().await;

    assert_eq!(session_project(&state, &session, ""), Some(project));
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

#[tokio::test]
async fn first_request_takes_project_from_location_index() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("mike").await?;
    seeded.location(project, "mike").await?;
    let state = seeded.boot().await?;
    let session = Uuid::new_v4().to_string();

    let found = session_project(&state, &session, &seeded.root("mike/sub"));

    assert_eq!(found, Some(project));
    assert_eq!(state.session_places.get(&session), Some(project));
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

#[tokio::test]
async fn replace_refreshes_in_memory_session_project() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let first = seeded.project("mike").await?;
    let second = seeded.project("mike/crates").await?;
    let session = seeded.session(first, 0).await?;
    let state = seeded.boot().await?;
    assert_eq!(state.session_places.get(&session), Some(first));

    let other = seeded.db.persist().await?;
    sqlx::query("UPDATE sessions.sessions SET project_id = $2 WHERE session_uuid = $1::uuid")
        .bind(&session)
        .bind(second)
        .execute(other.pool())
        .await?;
    state
        .change_feed
        .record(RowChangedTable::Sessions, Some(&session));

    assert!(
        wait_until(|| state.session_places.get(&session) == Some(second)).await,
        "the session's new project reaches the running state"
    );
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

#[tokio::test]
async fn location_index_follows_other_process_insert() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("gg").await?;
    let state = seeded.boot().await?;
    let running = persist(&state)?;
    let path = seeded.root("gg/src");
    assert!(running.location_index().locate(&path, None).is_none());

    seeded.location(project, "gg").await?;
    state
        .change_feed
        .record(RowChangedTable::ChangeGenerations, Some(PROJECT_LOCATIONS));

    assert!(
        wait_until(|| {
            running
                .location_index()
                .locate(&path, None)
                .is_some_and(|found| found.project_id == project)
        })
        .await,
        "a location written by another process reaches the running location index"
    );
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

#[tokio::test]
async fn first_request_signals_carry_request_place() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("signals").await?;
    seeded.location(project, "signals").await?;
    let location: Uuid =
        sqlx::query_scalar("SELECT location_uuid FROM projects.locations WHERE root_path = $1")
            .bind(seeded.root("signals"))
            .fetch_one(seeded.seed.pool())
            .await?;
    let state = seeded.boot().await?;
    let first = Uuid::new_v4().to_string();
    let found = crate::extract::signals::session_place(&state, &first, &seeded.root("signals/sub"));
    let expected = crate::store::persistence::session_tree::RequestPlace {
        project_id: project,
        location_uuid: Some(location),
    };
    assert_eq!(found, Some(expected));
    assert_eq!(state.session_places.place(&first), Some(expected));
    let mapped = Uuid::new_v4().to_string();
    let committed = crate::store::persistence::session_tree::RequestPlace {
        project_id: project,
        location_uuid: None,
    };
    state.session_places.set_place(mapped.clone(), committed);
    assert_eq!(
        crate::extract::signals::session_place(&state, &mapped, &seeded.root("signals/sub")),
        Some(committed)
    );
    assert_eq!(
        crate::extract::signals::session_place(&state, &Uuid::new_v4().to_string(), ""),
        None
    );
    state.shutdown().cancel();
    seeded.db.cleanup().await
}
