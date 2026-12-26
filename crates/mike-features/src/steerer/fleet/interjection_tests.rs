use std::sync::Arc;

use arc_swap::ArcSwap;
use serde_json::{Value, json};
use tokio::sync::RwLock;
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::context::FleetCtx;
use super::jobs::process;
use super::steerer_eval::tests::support::make_fleet_ctx;
use crate::feature_toggles::FeatureToggles;
use crate::llm::OpenRouterClient;
use crate::llm::decisions::typed_stub;
use crate::mike_state::InForce;
use crate::scoped_work::{Executor, execution};
use crate::session_jobs::Actor;
use crate::steerer::registry::SteererRegistry;
use crate::store::RequestStore;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::eval_repo::EvalPersist as _;
use crate::store::persistence::scoped_work::inputs::Completion;
use crate::store::persistence::session_claim::Selection;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_machine, seed_project,
};
use crate::store::retention::RetentionPolicy;

struct Fixture {
    handle: TestDbHandle,
    db: PersistHandle,
    ctx: FleetCtx,
    jev: MockServer,
    here: Executor,
    project: i64,
}

#[derive(Clone, Copy)]
struct Prompt {
    session: i64,
    request: i64,
    turn: i64,
}

fn reply(request: &Request) -> ResponseTemplate {
    let body: Value = request.body_json().unwrap_or_default();
    let answers: serde_json::Map<String, Value> = body["questions"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, question)| {
            let said = if question["type"] == "choice" {
                json!({"type": "choice", "choice": "stage_correction",
                       "probabilities": {"stage_correction": 0.8}})
            } else {
                json!({"type": "noul", "noul": 0.4})
            };
            (key.clone(), said)
        })
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "id": "jev", "model": "test/jev", "answers": answers,
        "usage": {"input_tokens": 1, "output_tokens": 1, "cost": 0.0001}
    }))
}

async fn here(db: &PersistHandle, machine: Uuid) -> anyhow::Result<Executor> {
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

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(handle) = acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let db = handle.persist().await?;
        let machine = seed_machine(db.pool(), Uuid::new_v4()).await?;
        let db = db.as_machine(machine);
        let here = here(&db, machine).await?;
        let project = seed_project(db.pool(), "/srv/interjections").await?;
        sqlx::query(
            "INSERT INTO steering.steerers
                    (name, display_name, description, agent_id, authority_id, default_mode_id, model,
                     priority, enabled, config, prompt, kind, trigger_point, invocation, auto_enrol)
             SELECT v.name, v.name, s.description, agent_id, authority_id, default_mode_id, model,
                    priority, true, '{\"debounce_turns\": 0}', 'Read it.', 'refocus', v.point,
                    'every_turn', false
               FROM (SELECT * FROM steering.steerers ORDER BY id LIMIT 1) s,
                    (VALUES ('on_prompt', 'user_prompt'), ('on_response', 'response')) v(name, point)",
        )
        .execute(db.pool())
        .await?;
        let jev = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(reply)
            .mount(&jev)
            .await;
        let llm = OpenRouterClient::new(
            "sk-test".to_owned(),
            "test/model".to_owned(),
            Some(jev.uri()),
            None,
        )?;
        let store = Arc::new(RwLock::new(RequestStore::new(RetentionPolicy::default())));
        let mut ctx = make_fleet_ctx(store, Some(db.clone()), llm);
        let toggles = FeatureToggles {
            decisions: true,
            ..FeatureToggles::default()
        };
        ctx.toggles = InForce::new(toggles, typed_stub::overlay(&jev.uri()));
        ctx.settings = ctx.toggles.clone();
        let rows = db.steerer().list_steerers().await?;
        ctx.steerer_registry = Arc::new(ArcSwap::from_pointee(SteererRegistry::from_rows(rows)));
        Ok(Some(Self {
            handle,
            db,
            ctx,
            jev,
            here,
            project,
        }))
    }

    async fn session(&self, launcher: &str, kind: &str) -> anyhow::Result<i64> {
        let session: i64 = sqlx::query_scalar(
            "INSERT INTO sessions.sessions
                    (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, launcher,
                     launcher_rule, launched_for)
             VALUES (gen_random_uuid(), $1, now(), now(), $2, 'stage_cwd', $3, 'temet_cwd',
                     '{\"issue\": \"temet-ai/mike#629\", \"stage\": \"review\", \"role\": \"reviewer\"}')
             RETURNING id",
        )
        .bind(self.project)
        .bind(kind)
        .bind(launcher)
        .fetch_one(self.db.pool())
        .await?;
        sqlx::query(
            "INSERT INTO steering.enrolments (session_id, steerer_id, mode_id, authority_id, enrolled_by)
             SELECT $1, id, default_mode_id, authority_id, 'auto' FROM steering.steerers
              WHERE name IN ('on_prompt', 'on_response')",
        )
        .bind(session)
        .execute(self.db.pool())
        .await?;
        Ok(session)
    }

    async fn prompt(&self, session: i64, opened_by: &str, text: &str) -> anyhow::Result<Prompt> {
        sqlx::query("UPDATE memory.operator_turns SET closed_at = now() WHERE session_id = $1")
            .bind(session)
            .execute(self.db.pool())
            .await?;
        let (request, turn): (i64, i64) = sqlx::query_as(
            "WITH asked AS (
                 INSERT INTO requests.requests (
                     session_id, project_id, method_id, path, is_streaming, message_count,
                     is_tool_loop, status_id, params, last_user_message, human_prompt,
                     turn_type_id, turn_origin_id, created_at, completed_at)
                 SELECT $1, $2, rm.id, '/v1/messages', true, 1, false, rs.id,
                        '{\"thinking_enabled\": false}', $3, $3, rtt.id, rto.id, now(), now()
                   FROM requests.methods rm, requests.statuses rs, requests.turn_types rtt,
                        requests.turn_origins rto
                  WHERE rm.code = 'POST' AND rs.code = 'complete' AND rtt.code = 'user_prompt'
                    AND rto.code = 'primary'
                 RETURNING id)
             INSERT INTO memory.operator_turns
                    (session_id, project_id, start_request_id, end_request_id, outcome_id,
                     classified_at, opened_by, user_prompt, final_assistant_text)
             SELECT $1, $2, asked.id, asked.id, o.id, now(), $4, $3, 'I ran the tests again.'
               FROM asked, memory.turn_outcomes o WHERE o.code = 'unknown'
             RETURNING start_request_id, id",
        )
        .bind(session)
        .bind(self.project)
        .bind(text)
        .bind(opened_by)
        .fetch_one(self.db.pool())
        .await?;
        sqlx::query("UPDATE requests.requests SET operator_turn_id = $1 WHERE id = $2")
            .bind(turn)
            .bind(request)
            .execute(self.db.pool())
            .await?;
        Ok(Prompt {
            session,
            request,
            turn,
        })
    }

    async fn run(
        &self,
        actor: (&str, Actor),
        prompt: Prompt,
        (event, instance): (&str, &str),
    ) -> anyhow::Result<Completion> {
        let (name, actor) = actor;
        sqlx::query(
            "DELETE FROM state.session_work WHERE session_id = $1 AND actor_kind = $2 AND actor_instance = $3",
        )
        .bind(prompt.session)
        .bind(name)
        .bind(instance)
        .execute(self.db.pool())
        .await?;
        sqlx::query(
            "SELECT state.queue_session_input($1, $2, $3, $4, $5, $4, now() - interval '1 second', $6)",
        )
        .bind(prompt.session)
        .bind(name)
        .bind(event)
        .bind(prompt.request)
        .bind(prompt.turn)
        .bind(instance)
        .execute(self.db.pool())
        .await?;
        let job = self
            .db
            .eval()
            .claim_input(name, self.here, Selection::default())
            .await?
            .ok_or_else(|| anyhow::anyhow!("no {name} job was claimed"))?;
        crate::session_state::actors::calls::forget(prompt.session);
        let done = execution::scoped(&self.db, &job, async {
            Box::pin(process(&self.ctx, &job, actor))
                .await
                .unwrap_or_else(|error| {
                    eprintln!("the {name} job ended: {error}");
                    Completion::Failure("execution_failed")
                })
        })
        .await;
        if !matches!(done, Completion::Accepted(..)) {
            job.finish(&self.db, done).await?;
        }
        Ok(done)
    }

    async fn intake(&self, prompt: Prompt) -> anyhow::Result<()> {
        let done = self
            .run(
                ("steering_intake", Actor::Intake),
                prompt,
                ("request", "steering_intake"),
            )
            .await?;
        anyhow::ensure!(matches!(done, Completion::Accepted(..)), "{done:?}");
        Ok(())
    }

    async fn prompt_steps(&self, prompt: Prompt) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM state.session_inputs i
               JOIN state.session_work w ON w.id = i.work_id
              WHERE w.actor_kind = 'fleet_steerer' AND i.event = 'user_prompt' AND i.request_id = $1",
        )
        .bind(prompt.request)
        .fetch_one(self.db.pool())
        .await?)
    }

    async fn asked(&self) -> anyhow::Result<Vec<Value>> {
        let requests = self
            .jev
            .received_requests()
            .await
            .ok_or_else(|| anyhow::anyhow!("the stub kept no requests"))?;
        Ok(requests
            .iter()
            .filter_map(|request| request.body_json::<Value>().ok())
            .filter(|body| body["questions"].is_object())
            .collect())
    }

    async fn cleanup(self) -> anyhow::Result<()> {
        self.db.pool().close().await;
        self.handle.cleanup().await
    }
}

#[tokio::test]
async fn intake_of_an_interjection_queues_no_user_prompt_steerer() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let stage = f.session("temet_work", "stage").await?;
    f.prompt(stage, "launcher", "Review the pull request.")
        .await?;
    let interjection = f
        .prompt(
            stage,
            "operator",
            "why are you as a reviewer rerunning tests",
        )
        .await?;
    f.intake(interjection).await?;

    let person = f.session("person", "interactive").await?;
    f.prompt(person, "operator", "Review the pull request.")
        .await?;
    let typed = f
        .prompt(person, "operator", "why are you rerunning tests")
        .await?;
    f.intake(typed).await?;

    assert_eq!(f.prompt_steps(typed).await?, 1);
    assert_eq!(f.prompt_steps(interjection).await?, 0);
    f.cleanup().await
}

type Row = (i64, i64, String, Option<String>, Option<f32>, bool);

#[tokio::test]
async fn intake_of_an_interjection_records_its_words_and_kind() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let stage = f.session("temet_work", "stage").await?;
    let brief = f
        .prompt(stage, "launcher", "TemeT: review the pull request.")
        .await?;
    f.intake(brief).await?;
    let words = "why are you as a reviewer rerunning tests and doing that. it is wasteful.";
    let interjection = f.prompt(stage, "operator", words).await?;
    f.intake(interjection).await?;
    f.intake(interjection).await?;

    let rows: Vec<Row> = sqlx::query_as(
        "SELECT session_id, request_id, text, kind, probability, classified_at IS NOT NULL
           FROM memory.interjections",
    )
    .fetch_all(f.db.pool())
    .await?;
    assert_eq!(
        rows,
        vec![(
            stage,
            interjection.request,
            words.to_owned(),
            Some("stage_correction".to_owned()),
            Some(0.8),
            true
        )]
    );
    let ledger: Vec<String> =
        sqlx::query_scalar("SELECT kind FROM memory.ask_ledger_entries WHERE session_id = $1")
            .bind(stage)
            .fetch_all(f.db.pool())
            .await?;
    assert_eq!(ledger, vec!["initial".to_owned()]);

    let asked = f.asked().await?;
    assert_eq!(asked.len(), 1, "one model call for the one interjection");
    assert_eq!(
        asked[0]["state"]["stage"],
        "temet-work started this session for mike#629 review (reviewer)"
    );
    assert_eq!(
        asked[0]["state"]["prior_turn_end"],
        "I ran the tests again."
    );
    f.cleanup().await
}

#[tokio::test]
async fn a_response_step_on_an_interjection_turn_judges_nothing() -> anyhow::Result<()> {
    let Some(f) = Fixture::new().await? else {
        return Ok(());
    };
    let stage = f.session("temet_herdr", "stage").await?;
    f.prompt(stage, "launcher", "TemeT: review it.").await?;
    let interjection = f.prompt(stage, "operator", "where are we?").await?;
    f.intake(interjection).await?;
    let before = f.asked().await?.len();
    let steerer: Uuid =
        sqlx::query_scalar("SELECT uuid FROM steering.steerers WHERE name = 'on_response'")
            .fetch_one(f.db.pool())
            .await?;
    let steerer = steerer.to_string();
    let done = f
        .run(
            ("fleet_steerer", Actor::Steer),
            interjection,
            ("response", &steerer),
        )
        .await?;
    assert!(matches!(done, Completion::Skip), "{done:?}");
    assert_eq!(f.asked().await?.len(), before);
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM steering.evaluations")
        .fetch_one(f.db.pool())
        .await?;
    assert_eq!(notes, 0);
    f.cleanup().await
}
