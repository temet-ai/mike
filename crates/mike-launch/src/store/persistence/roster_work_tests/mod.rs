mod claims;
mod completion;
mod refusals;
mod scaling;
mod source;
mod standing;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::scoped_work::Executor;
use crate::session_state::actors::PEOPLE_SEATS_AND_CODEX;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::boots::BootRow;
use crate::store::persistence::test_support::{
    NARRATED_ANSWER, TestDb, TestDbHandle, narrate_turn, seed_final_answers, seed_machine,
    seed_project, seed_session_turns,
};

use super::launch_repo::LaunchPersist;
use super::roster_side_call::{RosterWindow, SideCallRoster};
use super::roster_work::RosterJob;

const WINDOW: RosterWindow = RosterWindow {
    lookback_hours: 6,
    settle_secs: 0,
    min_gap_minutes: 0,
    limit: 4,
    kinds: PEOPLE_SEATS_AND_CODEX,
};

struct Fixture {
    persist: PersistHandle,
    db: TestDbHandle,
    project: i64,
    executor: Executor,
}

#[derive(Debug)]
struct WorkState {
    pending_generation: i64,
    processed_generation: i64,
    status: String,
    attempts: i32,
    retry_reason: String,
    due_at: DateTime<Utc>,
}

impl Fixture {
    async fn new() -> anyhow::Result<Self> {
        let Some(factory) = TestDb::bootstrap().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        let project =
            seed_project(persist.pool(), &format!("/srv/roster-{}", Uuid::new_v4())).await?;
        let executor = executor(&persist).await?;
        Ok(Self {
            persist,
            db,
            project,
            executor,
        })
    }

    async fn session(&self, kind: &str) -> anyhow::Result<(i64, Uuid)> {
        let session_uuid = Uuid::new_v4();
        let rule = if kind == "print" {
            "entrypoint_sdk"
        } else {
            "entrypoint_cli"
        };
        let id = sqlx::query_scalar!(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
             VALUES ($1, $2, now(), now(), $3, $4) RETURNING id",
            session_uuid, self.project, kind, rule,
        ).fetch_one(self.persist.pool()).await?;
        seed_session_turns(
            self.persist.pool(),
            &session_uuid.to_string(),
            self.project,
            1,
        )
        .await?;
        self.ready(id).await?;
        Ok((id, session_uuid))
    }

    async fn ready(&self, session_id: i64) -> anyhow::Result<()> {
        sqlx::query!("UPDATE state.session_work SET due_at = now() - interval '1 minute' WHERE session_id = $1", session_id)
            .execute(self.persist.pool()).await?;
        Ok(())
    }

    async fn state(&self, session_id: i64) -> anyhow::Result<WorkState> {
        Ok(sqlx::query_as!(WorkState,
            "SELECT pending_generation, processed_generation, status, attempts, retry_reason, due_at
               FROM state.session_work WHERE session_id = $1 AND actor_kind = 'roster_side_call'",
            session_id,
        )
        .fetch_one(self.persist.pool())
        .await?)
    }

    async fn claim(&self, limit: i64) -> anyhow::Result<Vec<RosterJob>> {
        Ok(self
            .persist
            .launch()
            .claim_roster_work(self.executor, RosterWindow { limit, ..WINDOW })
            .await?)
    }

    async fn changed(&self, session_id: i64, text: &str) -> anyhow::Result<()> {
        sqlx::query!(
            "UPDATE memory.operator_turns SET final_assistant_text = $2 WHERE session_id = $1",
            session_id,
            text
        )
        .execute(self.persist.pool())
        .await?;
        let turns: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM memory.operator_turns WHERE session_id = $1")
                .bind(session_id)
                .fetch_all(self.persist.pool())
                .await?;
        sqlx::query(
            "DELETE FROM responses.stream_blocks b USING memory.operator_turns t
              WHERE t.id = ANY($1) AND b.request_id = t.start_request_id",
        )
        .bind(&turns)
        .execute(self.persist.pool())
        .await?;
        seed_final_answers(self.persist.pool(), &turns).await
    }

    async fn complete(&self, job: &RosterJob, goal: &str) -> anyhow::Result<bool> {
        Ok(self.complete_result(job, goal).await?.committed)
    }

    async fn complete_result(
        &self,
        job: &RosterJob,
        goal: &str,
    ) -> anyhow::Result<super::roster_work::RosterCompletion> {
        Ok(self
            .persist
            .launch()
            .complete_roster_work(
                &job.claim,
                SideCallRoster {
                    session_id: job.claim.session_id(),
                    read_through: job.claim.input_changed_at,
                    goal,
                    next_steps: "Continue this session",
                    display_name: "session-work",
                },
            )
            .await?)
    }
}

async fn executor(persist: &PersistHandle) -> anyhow::Result<Executor> {
    let machine = seed_machine(persist.pool(), Uuid::new_v4()).await?;
    let boot_id = persist
        .insert_boot(&BootRow {
            machine_uuid: machine,
            instance_id: Uuid::new_v4().to_string(),
            boot_generation: Uuid::new_v4(),
            build_version: "test".to_owned(),
            build_sha: "scoped-work-test".to_owned(),
            build_committed_at: None,
            migration_version: None,
            db_tier: "shared",
            open_links: serde_json::json!([]),
            boot_load_ms: 0,
        })
        .await?;
    Ok(Executor { machine, boot_id })
}
