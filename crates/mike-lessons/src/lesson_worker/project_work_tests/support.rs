use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sqlx::postgres::PgListener;
use uuid::Uuid;

use super::embedder::Embedder;
use crate::analysis::EmbeddingService;
use crate::change_feed::ChangeFeed;
use crate::config::ProxyConfig;
use crate::config::live::LiveConfig;
use crate::lesson_worker::consolidation_worker::{Job, Worker};
use crate::lesson_worker::session_consolidation::{Pass, PassOptions, consolidate_project};
use crate::machine_state::{Capability, CapabilityRow};
use crate::scoped_work::Executor;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::Claim;
use crate::store::persistence::state::boots::BootRow;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_machine, seed_project,
};

pub struct Machine {
    pub persist: PersistHandle,
    pub executor: Executor,
    pub worker: Worker,
}

pub struct World {
    pub db: TestDbHandle,
    pub machines: Vec<Machine>,
    pub embedder: Embedder,
}

#[derive(Debug, sqlx::FromRow)]
pub struct Work {
    pub due_at: DateTime<Utc>,
    pub due_in_secs: f64,
    pub attempts: i32,
    pub waits: i32,
    pub refused: Value,
    pub unanswered: Value,
    pub last_error: Option<String>,
    pub held: bool,
}

async fn boot_on(persist: &PersistHandle, machine: Uuid) -> anyhow::Result<Executor> {
    seed_machine(persist.pool(), machine).await?;
    let boot_id = persist
        .insert_boot(&BootRow {
            machine_uuid: machine,
            instance_id: Uuid::new_v4().to_string(),
            boot_generation: Uuid::new_v4(),
            build_version: "test".to_owned(),
            build_sha: "project-work-test".to_owned(),
            build_committed_at: None,
            migration_version: None,
            db_tier: "shared",
            open_links: serde_json::json!([]),
            boot_load_ms: 0,
        })
        .await?;
    Ok(Executor { machine, boot_id })
}

pub async fn consolidate_once(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
    project: i64,
) -> anyhow::Result<Pass> {
    let machine = Uuid::new_v4();
    let executor = boot_on(persist, machine).await?;
    let claim: Claim = sqlx::query_as(
        "INSERT INTO state.project_work (project_id, purpose, machine_uuid, boot_id, fence, expires_at)
         VALUES ($1, 'raw_to_daily', $2, $3, 1, now() + interval '5 minutes')
         RETURNING id, project_id, machine_uuid, boot_id, fence, attempts, waits, refused,
                   unanswered",
    )
    .bind(project)
    .bind(machine)
    .bind(executor.boot_id)
    .fetch_one(persist.pool())
    .await?;
    let options = PassOptions {
        dedup_threshold: 0.85,
        batch: 50,
    };
    Ok(consolidate_project(persist, embedding, &claim, options).await?)
}

impl Machine {
    async fn join(db: &TestDbHandle, embedder: &Embedder, batch: i64) -> anyhow::Result<Self> {
        let machine = Uuid::new_v4();
        let persist = db.persist().await?.as_machine(machine);
        let executor = boot_on(&persist, machine).await?;
        persist
            .record_capabilities(&[CapabilityRow::new(Capability::EmbedderEndpoint, true, None)])
            .await?;
        let feed = ChangeFeed::new();
        persist.attach_change_feed(feed.clone());
        let config = ProxyConfig::default();
        let worker = Worker {
            persist: persist.clone(),
            embedding: embedder.service(),
            live_config: Arc::new(LiveConfig::new(config.clone(), config)),
            toggles: crate::mike_state::InForce::default(),
            feed,
            batch,
        };
        Ok(Self {
            persist,
            executor,
            worker,
        })
    }

    pub async fn claim(&self) -> anyhow::Result<Vec<Job>> {
        self.worker
            .claim(self.executor, 2)
            .await
            .map_err(|refusal| anyhow::anyhow!("refused: {}", refusal.in_words()))
    }

    pub async fn round(&self) -> anyhow::Result<Vec<Result<bool, String>>> {
        let mut outcomes = Vec::new();
        for job in self.claim().await? {
            outcomes.push(self.worker.perform(job).await);
        }
        Ok(outcomes)
    }
}

impl World {
    pub async fn new(machines: usize, batch: i64) -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let embedder = Embedder::start().await?;
        crate::mike_state::listener::set(crate::mike_state::listener::ListenerState::Connected);
        crate::mike_state::feed::alive(true);
        let mut joined = Vec::new();
        for _ in 0..machines {
            joined.push(Machine::join(&db, &embedder, batch).await?);
        }
        let mut listener = PgListener::connect(&db.database_url).await?;
        listener.listen("proxy.row_changed").await?;
        let feeds: Vec<ChangeFeed> = joined.iter().map(|m| m.worker.feed.clone()).collect();
        tokio::spawn(async move {
            while let Ok(notification) = listener.recv().await {
                let payload: Value =
                    serde_json::from_str(notification.payload()).unwrap_or_default();
                if payload["table"] == "lessons" {
                    for feed in &feeds {
                        feed.record(RowChangedTable::Lessons, None);
                    }
                }
            }
        });
        Ok(Self {
            db,
            machines: joined,
            embedder,
        })
    }

    pub fn persist(&self) -> &PersistHandle {
        &self.machines[0].persist
    }

    pub async fn project(&self, name: &str) -> anyhow::Result<i64> {
        seed_project(self.persist().pool(), name).await
    }

    pub async fn lesson(&self, project: i64, text: &str, minutes_old: i32) -> anyhow::Result<i64> {
        let lesson = self
            .persist()
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: project,
                kind: "convention",
                text,
                topic: None,
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?;
        sqlx::query("UPDATE memory.lessons SET created_at = now() - make_interval(mins => $2) WHERE id = $1")
            .bind(lesson.id)
            .bind(minutes_old)
            .execute(self.persist().pool())
            .await?;
        Ok(lesson.id)
    }

    pub async fn stage(&self, lesson: i64) -> anyhow::Result<String> {
        Ok(sqlx::query_scalar(
            "SELECT s.code FROM memory.lessons l JOIN memory.lesson_stages s ON s.id = l.stage_id
              WHERE l.id = $1",
        )
        .bind(lesson)
        .fetch_one(self.persist().pool())
        .await?)
    }

    pub async fn promotions(&self, lesson: i64) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM memory.consolidation_actions a
               JOIN memory.consolidation_action_kinds k ON k.id = a.action_kind_id
              WHERE a.lesson_id = $1 AND k.code = 'promoted_to_daily'",
        )
        .bind(lesson)
        .fetch_one(self.persist().pool())
        .await?)
    }

    pub async fn work(&self, project: i64) -> anyhow::Result<Work> {
        self.work_for(project, "raw_to_daily").await
    }

    pub async fn work_for(&self, project: i64, purpose: &str) -> anyhow::Result<Work> {
        Ok(sqlx::query_as(
            "SELECT due_at, extract(epoch FROM due_at - now())::float8 AS due_in_secs, attempts, waits, refused, unanswered, last_error,
                    expires_at IS NOT NULL AS held
               FROM state.project_work WHERE project_id = $1 AND purpose = $2",
        )
        .bind(project)
        .bind(purpose)
        .fetch_one(self.persist().pool())
        .await?)
    }

    pub async fn pass_time(&self, by: Duration) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE state.project_work
                SET due_at = due_at - $1, expires_at = expires_at - $1,
                    refused = (SELECT coalesce(jsonb_agg(
                                          CASE WHEN r ->> 'retry_at' IS NULL THEN r
                                               ELSE jsonb_set(r, '{retry_at}',
                                                    to_jsonb((r ->> 'retry_at')::timestamptz - $1)) END), '[]')
                                 FROM jsonb_array_elements(refused) r)",
        )
        .bind(sqlx::postgres::types::PgInterval {
            months: 0,
            days: 0,
            microseconds: by.num_microseconds().unwrap_or(i64::MAX),
        })
        .execute(self.persist().pool())
        .await?;
        for machine in &self.machines {
            machine.persist.lessons().forget_idle_projects();
        }
        Ok(())
    }

    pub async fn finish(self) -> anyhow::Result<()> {
        let Self { db, machines, .. } = self;
        for machine in machines {
            machine.persist.pool().close().await;
        }
        db.cleanup().await
    }
}
