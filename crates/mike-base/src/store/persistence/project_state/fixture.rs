use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::session_tree::RequestPlace;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

pub(crate) struct Fixture {
    pub(crate) db: TestDbHandle,
    pub(crate) handle: PersistHandle,
    pub(crate) sentinel: i64,
    pub(crate) machine: Uuid,
    pub(crate) other_machine: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) project_id: i64,
    pub(crate) location: Option<Uuid>,
    pub(crate) resolution: String,
}

impl Fixture {
    pub(crate) async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        Self::from_db(db).await
    }

    pub(crate) async fn shared() -> anyhow::Result<Self> {
        let factory = crate::store::persistence::test_support::TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        Self::from_db(factory.acquire().await?).await
    }

    async fn from_db(db: TestDbHandle) -> anyhow::Result<Self> {
        let handle = db.persist().await?;
        let sentinel = handle.sentinel_project_id().await?;
        let machine = Uuid::new_v4();
        let other_machine = Uuid::new_v4();
        crate::store::persistence::test_support::seed_machine(handle.pool(), machine).await?;
        crate::store::persistence::test_support::seed_machine(handle.pool(), other_machine).await?;
        handle.set_host_machine(machine);
        Ok(Self {
            db,
            handle,
            sentinel,
            machine,
            other_machine,
        })
    }

    pub(crate) async fn second_handle(&self, host: Uuid) -> anyhow::Result<PersistHandle> {
        let handle = self.db.persist().await?;
        handle.set_host_machine(host);
        Ok(handle)
    }

    pub(crate) fn root(&self, rel: &str) -> String {
        format!("/srv/ps-{}/{rel}", self.machine.simple())
    }

    pub(crate) async fn project(&self, rel: &str) -> anyhow::Result<i64> {
        seed_project(self.handle.pool(), &self.root(rel)).await
    }

    pub(crate) async fn location_on(
        &self,
        machine: Uuid,
        project: i64,
        root: &str,
    ) -> anyhow::Result<Uuid> {
        Ok(sqlx::query_scalar(
            "INSERT INTO projects.locations(project_id, machine_uuid, root_path, replacement_done_at)
             VALUES ($1, $2, $3, now()) RETURNING location_uuid",
        )
        .bind(project)
        .bind(machine)
        .bind(root)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub(crate) async fn location(&self, project: i64, root: &str) -> anyhow::Result<Uuid> {
        self.location_on(self.machine, project, root).await
    }

    pub(crate) async fn session_on(
        &self,
        machine: Option<Uuid>,
        cwd: Option<&str>,
        placed: Option<(i64, Option<Uuid>, &str)>,
    ) -> anyhow::Result<Uuid> {
        let (project, location, resolution) = placed.unwrap_or((self.sentinel, None, "unresolved"));
        Ok(sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                 (session_uuid, project_id, cwd, machine_uuid, location_uuid, project_resolution,
                  first_seen, last_seen)
             VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, now(), now())
             RETURNING session_uuid",
        )
        .bind(project)
        .bind(cwd)
        .bind(machine)
        .bind(location)
        .bind(resolution)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub(crate) async fn unresolved(&self, cwd: &str) -> anyhow::Result<Uuid> {
        self.session_on(Some(self.machine), Some(cwd), None).await
    }

    pub(crate) async fn located(
        &self,
        cwd: &str,
        project: i64,
        location: Uuid,
        resolution: &str,
    ) -> anyhow::Result<Uuid> {
        self.session_on(
            Some(self.machine),
            Some(cwd),
            Some((project, Some(location), resolution)),
        )
        .await
    }

    pub(crate) async fn requests(&self, session: Uuid, count: i64) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO requests.requests (
                 session_id, project_id, method_id, path, is_streaming,
                 message_count, is_tool_loop, status_id,
                 params, last_user_message, human_prompt, turn_type_id,
                 turn_origin_id, created_at, completed_at)
             SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 1, false, rs.id,
                    '{}'::jsonb, '', '', rtt.id, rto.id, now(), now()
               FROM sessions.sessions s, generate_series(1, $2),
                    requests.methods rm, requests.statuses rs,
                    requests.turn_types rtt, requests.turn_origins rto
              WHERE s.session_uuid = $1 AND rm.code = 'POST' AND rs.code = 'complete'
                AND rtt.code = 'user_prompt' AND rto.code = 'primary'",
        )
        .bind(session)
        .bind(count)
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }

    pub(crate) async fn placed(&self, session: Uuid) -> anyhow::Result<Placed> {
        let (project_id, location, resolution) = sqlx::query_as::<_, (i64, Option<Uuid>, String)>(
            "SELECT project_id, location_uuid, project_resolution FROM sessions.sessions
              WHERE session_uuid = $1",
        )
        .bind(session)
        .fetch_one(self.handle.pool())
        .await?;
        Ok(Placed {
            project_id,
            location,
            resolution,
        })
    }

    pub(crate) async fn cached_place(&self, session: Uuid) -> Option<RequestPlace> {
        let test_database_limit = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        self.handle
            .session_place_map()
            .resolve(
                Some(&self.handle),
                &session.to_string(),
                test_database_limit,
            )
            .await
            .place()
    }

    pub(crate) async fn cached_project(&self, session: Uuid) -> Option<i64> {
        self.cached_place(session)
            .await
            .map(|place| place.project_id)
    }

    pub(crate) async fn request_projects(&self, session: Uuid) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT r.project_id FROM requests.requests r
               JOIN sessions.sessions s ON s.id = r.session_id
              WHERE s.session_uuid = $1 ORDER BY 1",
        )
        .bind(session)
        .fetch_all(self.handle.pool())
        .await?)
    }

    pub(crate) async fn deepest(
        &self,
        machine: Uuid,
        path: &str,
        floor: Option<&str>,
    ) -> anyhow::Result<Option<Uuid>> {
        Ok(
            sqlx::query_scalar("SELECT projects.deepest_location($1, $2, $3)")
                .bind(machine)
                .bind(path)
                .bind(floor)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }
}
