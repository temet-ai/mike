use std::sync::Arc;
use std::time::Duration;

use arc_swap::ArcSwap;
use serde_json::{Value, json};
use uuid::Uuid;

use super::super::*;
use super::models::{Claude, Jev};
use crate::config::persist_bootstrap::PersistLlmUsageSink;
use crate::feature_toggles::FeatureToggles;
use crate::llm::LlmRole;
use crate::llm::limiter::CallLimiter;
use crate::mike_state::InForce;
use crate::scoped_work::{Executor, execution};
use crate::settings::SettingsOverlay;
use crate::steerer::fleet::steerer_eval::tests::support::make_fleet_ctx;
use crate::steerer::registry::SteererRegistry;
use crate::store::RequestStore;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::scoped_work::checkpoints::Checkpoint;
use crate::store::persistence::session_claim::Selection;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_machine, seed_project,
};
use crate::store::retention::RetentionPolicy;

pub struct Stage {
    pub db: PersistHandle,
    pub jev: Jev,
    pub claude: Claude,
    pub verifier: Uuid,
    pub second: Uuid,
    pub here: Executor,
    handle: TestDbHandle,
    project: i64,
    settings: Box<SettingsOverlay>,
    ctx: Box<FleetCtx>,
}

#[derive(Clone, Copy)]
pub struct Session {
    pub id: i64,
}

#[derive(Clone, Copy)]
pub struct Turn {
    pub id: i64,
    pub judged: i64,
}

pub struct Calls {
    pub name: &'static str,
    pub operation: &'static str,
    pub targets: Vec<String>,
}

pub fn bash(targets: &[&str]) -> Calls {
    Calls {
        name: "Bash",
        operation: "execute",
        targets: targets.iter().map(|t| (*t).to_owned()).collect(),
    }
}

const OFF: &[&str] = &["verifier_precheck", "note_gate", "criteria_source"];

async fn boot(db: &PersistHandle, machine: Uuid) -> anyhow::Result<Executor> {
    let boot_id = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, instance_id, boot_generation, build_version,
                                  build_sha, db_tier, open_links, boot_load_ms)
         VALUES ($1, gen_random_uuid()::text, gen_random_uuid(), 'test', 'test', 'shared', '[]', 0)
         RETURNING id",
    )
    .bind(machine)
    .fetch_one(db.pool())
    .await?;
    Ok(Executor { machine, boot_id })
}

async fn verifiers(db: &PersistHandle) -> anyhow::Result<(Uuid, Uuid)> {
    Ok(sqlx::query_as(
        "WITH one AS (
             UPDATE steering.steerers
                SET trigger_point='response', invocation='every_turn', pattern=NULL, enabled=true,
                    auto_enrol=false, model='claude/sonnet', prompt='Judge the work.',
                    config='{\"debounce_turns\": 0, \"confidence_threshold\": 0.7}'
              WHERE kind='verifier' RETURNING *),
         two AS (
             INSERT INTO steering.steerers
                    (name,display_name,description,agent_id,authority_id,default_mode_id,model,
                     priority,enabled,config,prompt,kind,trigger_point,invocation)
             SELECT 'second',display_name,description,agent_id,authority_id,default_mode_id,model,
                    priority,enabled,config,prompt,kind,trigger_point,invocation FROM one
             RETURNING uuid)
         SELECT one.uuid, two.uuid FROM one, two",
    )
    .fetch_one(db.pool())
    .await?)
}

impl Stage {
    pub async fn new() -> anyhow::Result<Self> {
        Box::pin(Self::build()).await
    }

    async fn build() -> anyhow::Result<Self> {
        let Some(handle) = acquire_ephemeral_db().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let db = handle.persist().await?;
        let project = seed_project(db.pool(), &format!("/srv/{}", Uuid::new_v4())).await?;
        let machine = seed_machine(db.pool(), Uuid::new_v4()).await?;
        let here = boot(&db, machine).await?;
        let db = db.as_machine(machine);
        let (verifier, second) = verifiers(&db).await?;
        let jev = Jev::start().await?;
        let window = Duration::from_secs(60);
        let sink = PersistLlmUsageSink::new(db.clone(), Default::default()).await;
        let llm = OpenRouterClient::new_with_limiter(
            "sk-test".to_owned(),
            "test/model".to_owned(),
            Some(jev.url.clone()),
            Some(Duration::from_secs(20)),
            Arc::new(CallLimiter::new(1_000, window, 1_000, window)),
        )?
        .with_usage_sink(Arc::new(sink))
        .with_role(LlmRole::Steerer);
        let store = Arc::new(tokio::sync::RwLock::new(RequestStore::new(
            RetentionPolicy::default(),
        )));
        let mut settings = Box::<SettingsOverlay>::default();
        settings.decisions_timeout_ms = 20_000;
        for point in OFF {
            settings
                .decisions_point_modes
                .insert((*point).to_owned(), "off".to_owned());
        }
        let rows = db.steerer().list_steerers().await?;
        let mut ctx = make_fleet_ctx(store, Some(db.clone()), llm);
        ctx.steerer_registry = Arc::new(ArcSwap::from_pointee(SteererRegistry::from_rows(rows)));
        let mut stage = Self {
            claude: Claude::install()?,
            db,
            jev,
            verifier,
            second,
            here,
            handle,
            project,
            settings: Box::default(),
            ctx: Box::new(ctx),
        };
        stage.set(settings);
        Ok(stage)
    }

    fn set(&mut self, settings: Box<SettingsOverlay>) {
        let toggles = FeatureToggles {
            decisions: true,
            ..FeatureToggles::default()
        };
        self.settings = settings.clone();
        self.ctx.settings = InForce::new(toggles, *settings);
        self.ctx.toggles = self.ctx.settings.clone();
    }

    pub fn keep_verdicts(&mut self, on: bool) {
        let mut settings = self.settings.clone();
        settings.steerer_retain_pass_verdicts = on;
        self.set(settings);
    }

    pub fn change_verifier(&self, change: impl Fn(&mut crate::steerer::registry::Steerer)) {
        let mut registry = (*self.ctx.steerer_registry.load_full()).clone();
        for steerer in &mut registry.steerers {
            change(steerer);
        }
        self.ctx.steerer_registry.store(Arc::new(registry));
    }

    pub async fn another_machine(&self) -> anyhow::Result<Executor> {
        let machine = seed_machine(self.db.pool(), Uuid::new_v4()).await?;
        boot(&self.db, machine).await
    }

    pub async fn session(&self, criteria: &[&str]) -> anyhow::Result<Session> {
        let uuid = Uuid::new_v4();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, kind, kind_rule)
             VALUES ($1, $2, now(), now(), 'interactive', 'entrypoint_cli') RETURNING id",
        )
        .bind(uuid)
        .bind(self.project)
        .fetch_one(self.db.pool())
        .await?;
        sqlx::query(
            "INSERT INTO steering.enrolments (session_id,steerer_id,mode_id,authority_id,enrolled_by)
             SELECT $1,id,default_mode_id,authority_id,'auto' FROM steering.steerers
              WHERE kind='verifier' ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .execute(self.db.pool())
        .await?;
        self.ask(Session { id }, "initial", "Please finish the work.")
            .await?;
        if !criteria.is_empty() {
            sqlx::query(
                "WITH map AS (
                     INSERT INTO memory.acceptance_criteria_maps (session_id,version,ask_entry_count)
                     VALUES ($1,1,1) RETURNING id)
                 INSERT INTO memory.acceptance_criteria (map_id,ord,criterion,provenance,operator_span)
                 SELECT map.id,c.ord,c.text,'operator','said so'
                   FROM map, unnest($2::text[]) WITH ORDINALITY AS c(text,ord)",
            )
            .bind(id)
            .bind(criteria)
            .execute(self.db.pool())
            .await?;
        }
        Ok(Session { id })
    }

    pub async fn ask(&self, session: Session, kind: &str, text: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.ask_ledger_entries (session_id,kind,content) VALUES ($1,$2,$3)",
        )
        .bind(session.id)
        .bind(kind)
        .bind(text)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    pub async fn reserve(&self) -> anyhow::Result<i64> {
        Ok(self.db.reserve_request_id().await?)
    }

    pub async fn request(&self, session: Session, id: i64, prompt: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO requests.requests (
                 id, session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt, turn_type_id,
                 turn_origin_id, created_at, completed_at)
             OVERRIDING SYSTEM VALUE
             SELECT $1, $2, $3, rm.id, '/v1/messages', true, 1, false, rs.id, '{\"thinking_enabled\": false}', $4, $4, rtt.id,
                    rto.id, clock_timestamp(), clock_timestamp()
               FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                    requests.turn_origins rto
              WHERE rm.code='POST' AND rs.code='complete' AND rtt.code='user_prompt'
                AND rto.code='primary'",
        )
        .bind(id)
        .bind(session.id)
        .bind(self.project)
        .bind(prompt)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    pub async fn calls(
        &self,
        session: Session,
        request: i64,
        calls: &Calls,
    ) -> anyhow::Result<Vec<i64>> {
        Ok(sqlx::query_scalar(
            "INSERT INTO tools.uses
                    (wire_tool_use_id,request_id,ord,tool_name,input,operation,session_id)
             SELECT 'toolu_'||$1||'_'||c.ord,$1,c.ord,$2,jsonb_build_object('command',c.target),$3,$4
               FROM unnest($5::text[]) WITH ORDINALITY AS c(target,ord) RETURNING id",
        )
        .bind(request)
        .bind(calls.name)
        .bind(calls.operation)
        .bind(session.id)
        .bind(&calls.targets)
        .fetch_all(self.db.pool())
        .await?)
    }

    pub async fn results(
        &self,
        session: Session,
        calls: &[i64],
        request: i64,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO tools.results
                    (request_id,tool_use_id,ord,is_error,content,content_sha256,content_bytes,session_id)
             SELECT $1,id,ord,false,'\"fine\"',repeat('0',64),4,$2
               FROM unnest($3::bigint[]) WITH ORDINALITY AS c(id,ord)",
        )
        .bind(request)
        .bind(session.id)
        .bind(calls)
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    pub async fn close(
        &self,
        session: Session,
        (first, last): (i64, i64),
        text: &str,
    ) -> anyhow::Result<Turn> {
        let id: i64 = sqlx::query_scalar(
            "WITH turn AS (
                 INSERT INTO memory.operator_turns
                        (session_id,project_id,start_request_id,end_request_id,outcome_id,
                         classified_at,closed_at,final_assistant_text)
                 SELECT $1,$2,$3,$4,id,now(),clock_timestamp(),$5
                   FROM memory.turn_outcomes WHERE code='unknown' RETURNING id),
             said AS (
                 INSERT INTO responses.stream_blocks
                        (request_id,session_id,block_type_id,seq_ord,content,content_sha256,byte_size)
                 SELECT $4,$1,id,0,$5,repeat('0',64),1
                   FROM responses.stream_block_types WHERE code='text'),
             named AS (
                 UPDATE requests.requests SET operator_turn_id=(SELECT id FROM turn)
                  WHERE session_id=$1 AND id BETWEEN $3 AND $4)
             SELECT id FROM turn",
        )
        .bind(session.id)
        .bind(self.project)
        .bind(first)
        .bind(last)
        .bind(text)
        .fetch_one(self.db.pool())
        .await?;
        sqlx::query("UPDATE requests.requests SET operator_turn_id=$1 WHERE id BETWEEN $2 AND $3")
            .bind(id)
            .bind(first)
            .bind(last)
            .execute(self.db.pool())
            .await?;
        Ok(Turn { id, judged: last })
    }

    pub async fn turn(&self, session: Session, calls: &Calls, text: &str) -> anyhow::Result<Turn> {
        let (work, end) = (self.reserve().await?, self.reserve().await?);
        self.request(session, work, "Please go on.").await?;
        let made = self.calls(session, work, calls).await?;
        self.request(session, end, "Please go on.").await?;
        self.results(session, &made, end).await?;
        self.close(session, (work, end), text).await
    }

    pub async fn queue(&self, session: Session, turn: Turn, verifier: Uuid) -> anyhow::Result<()> {
        sqlx::query(
            "SELECT state.queue_session_input($1,'fleet_steerer','response',$2,$3,$2,
                                              now()-interval '1 second',$4)",
        )
        .bind(session.id)
        .bind(turn.judged)
        .bind(turn.id)
        .bind(verifier.to_string())
        .execute(self.db.pool())
        .await?;
        Ok(())
    }

    pub async fn claim(&self, by: Executor) -> anyhow::Result<Input> {
        let db = self.db.clone().as_machine(by.machine);
        db.eval()
            .claim_input("fleet_steerer", by, Selection::default())
            .await?
            .ok_or_else(|| anyhow::anyhow!("no step was claimed"))
    }

    pub async fn run(&self, job: &Input) -> anyhow::Result<Completion> {
        crate::session_state::actors::calls::forget(job.claim.session_id());
        let done = execution::scoped(&self.db, job, async {
            Box::pin(process(&self.ctx, job, Actor::Steer))
                .await
                .unwrap_or_else(|error| {
                    eprintln!("the step ended: {error}");
                    Completion::Failure("execution_failed")
                })
        })
        .await;
        if !matches!(done, Completion::Accepted(..)) {
            job.finish(&self.db, done).await?;
        }
        Ok(done)
    }

    pub async fn judge(&self, session: Session, turn: Turn, by: Executor) -> anyhow::Result<Input> {
        self.queue(session, turn, self.verifier).await?;
        let job = self.claim(by).await?;
        let done = self.run(&job).await?;
        anyhow::ensure!(matches!(done, Completion::Accepted(..)), "{done:?}");
        Ok(job)
    }

    pub async fn expire(&self, job: &Input) -> anyhow::Result<()> {
        sqlx::query(
            "UPDATE state.session_work SET claim_expires_at=now()-interval '1 second' WHERE id=$1",
        )
        .bind(job.claim.id)
        .execute(self.db.pool())
        .await?;
        self.db.recover_session_work("fleet_steerer").await?;
        sqlx::query("UPDATE state.session_work SET due_at=now() WHERE id=$1")
            .bind(job.claim.id)
            .execute(self.db.pool())
            .await?;
        Ok(())
    }

    pub async fn saved(&self, job: &Input) -> anyhow::Result<Checkpoint> {
        self.db
            .latest_checkpoint(job.claim.id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no assessment was saved"))
    }

    pub async fn count(&self, query: &'static str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(query).fetch_one(self.db.pool()).await?)
    }

    pub async fn snapshot(&self) -> anyhow::Result<Value> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                 'versions', (SELECT jsonb_agg(to_jsonb(c) ORDER BY c.id) FROM state.actor_checkpoints c),
                 'inputs', (SELECT jsonb_agg(to_jsonb(i) ORDER BY i.id) FROM state.session_inputs i),
                 'output', (SELECT jsonb_agg(to_jsonb(o)) FROM state.steering_output o),
                 'notes', (SELECT count(*) FROM steering.interventions),
                 'evaluations', (SELECT jsonb_agg(jsonb_build_object('s',e.status,'v',e.verdict_json)
                                                  ORDER BY e.id) FROM steering.evaluations e))",
        )
        .fetch_one(self.db.pool())
        .await?)
    }

    pub async fn cleanup(self) -> anyhow::Result<()> {
        self.db.pool().close().await;
        self.handle.cleanup().await
    }
}

pub fn item<'v>(body: &'v Value, text: &str) -> &'v Value {
    static NONE: Value = Value::Null;
    body["items"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["text"] == json!(text))
        .unwrap_or(&NONE)
}

pub fn questions(request: &Value) -> Vec<&str> {
    request["state"]["criteria"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, criterion)| criterion["text"].as_str())
        .collect()
}
