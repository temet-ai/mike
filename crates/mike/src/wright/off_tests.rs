use std::sync::Arc;

use serde_json::Value;
use tokio::time::Instant;
use uuid::Uuid;

use super::conversation::fakes_tests::{FakeEngine, FakeSteers};
use super::conversation::{self, Conversation};
use super::investigate::worker::{self as engineer, Pass as EngineerPass};
use super::remedies::{self, Owners, Wake};
use super::watch::notices::Notices;
use super::watch::{self, Schedule, WatchContext};
use super::{followups, repair};
use crate::config::ProxyConfig;
use crate::feature_toggles::FeatureToggles;
use crate::mike_state::MikeState;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::mike_now::MikeNowRow;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};
use crate::worker_state::WorkerRecord;

struct Env {
    db: TestDbHandle,
    state: AppState,
    persist: PersistHandle,
}

impl Env {
    async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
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
            &db.database_url,
        ])?;
        let state = AppState::new(config).await?;
        let persist = state
            .persist()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("persistence is required"))?;
        Ok(Self { db, state, persist })
    }

    fn switch(&self, wright: bool) {
        self.state.in_force.set_toggles(FeatureToggles {
            wright,
            ..FeatureToggles::default()
        });
    }

    async fn waiting_work(&self) -> anyhow::Result<()> {
        let project = seed_project(self.persist.pool(), "/wright/off").await?;
        sqlx::raw_sql(
            "INSERT INTO wright.check_runs (check_name, source, cadence, started_at, outcome)
             VALUES ('undelivered_mail', 'capture_db', 'regular', now(), 'fail');
             INSERT INTO wright.causes (check_name, key) VALUES ('undelivered_mail', 'one'),
                                                                ('undelivered_mail', 'two');
             INSERT INTO wright.problems (check_name, source, scope, resource, state, cause_id)
             SELECT 'undelivered_mail', 'capture_db', 'mail', gen_random_uuid()::text, 'open', id
               FROM wright.causes;
             INSERT INTO wright.episodes (problem_id, opened_by_run, last_seen_run, evidence)
             SELECT p.id, r.id, r.id, '{}' FROM wright.problems p, wright.check_runs r;
             INSERT INTO wright.investigations (mode, problem_id, session_uuid, state, host,
                                                deadline_at, ended_at)
             SELECT 'investigate', min(id), gen_random_uuid(), 'finished', 'test', now(), now()
               FROM wright.problems;
             INSERT INTO wright.findings (investigation_id, problem_id, symptom, suspected_cause,
                                          confirmed_cause, cause_established, owning_part, kind,
                                          remedy, evidence)
             SELECT id, problem_id, 's', 'c', 'c', true, 'README.md', 'code_defect', 'r', '[1]'
               FROM wright.investigations;
             INSERT INTO wright.followups (kind, check_name, title, body)
             VALUES ('hardening', 'undelivered_mail', 'title', 'body');
             INSERT INTO wright.messages (author, body, client_msg_id)
             VALUES ('operator', 'what is wrong?', 'off-1');
             INSERT INTO wright.reply_jobs (message_id) SELECT id FROM wright.messages;",
        )
        .execute(self.persist.pool())
        .await?;
        sqlx::query(
            "WITH s AS (INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
                        VALUES ($1, $2, now(), now()) RETURNING id),
             r AS (INSERT INTO requests.requests (
                       session_id, project_id, method_id, path, is_streaming, message_count,
                       is_tool_loop, status_id, params, last_user_message, human_prompt,
                       turn_type_id, turn_origin_id, created_at)
                   SELECT s.id, $2, m.id, '/v1/messages', true, 1, false, st.id, '{}', '', '',
                          t.id, o.id, now()
                     FROM s, requests.methods m, requests.statuses st, requests.turn_types t,
                          requests.turn_origins o, generate_series(1, 5)
                    WHERE m.code = 'POST' AND st.code = 'complete' AND t.code = 'user_prompt'
                      AND o.code = 'primary'
                   RETURNING id)
             INSERT INTO requests.errors (request_id, message) SELECT id, 'stream aborted' FROM r",
        )
        .bind(Uuid::new_v4())
        .bind(project)
        .execute(self.persist.pool())
        .await?;
        Ok(())
    }

    async fn rows(&self) -> anyhow::Result<Value> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_object_agg(table_name, (xpath('/row/n/text()', query_to_xml(
                        format('SELECT count(*) AS n FROM wright.%I', table_name),
                        false, true, '')))[1]::text)
               FROM information_schema.tables
              WHERE table_schema = 'wright' AND table_type = 'BASE TABLE'",
        )
        .fetch_one(self.persist.pool())
        .await?)
    }
}

fn state(up: bool) -> MikeState {
    let mut machine = MikeNowRow::for_tests(Uuid::from_u128(1));
    machine.up = up;
    MikeState {
        read_at: Some(chrono::DateTime::UNIX_EPOCH),
        machines: vec![machine],
        ..MikeState::default()
    }
}

async fn watch_turns(env: &Env, turns: usize) -> WorkerRecord {
    let (states, seen) = tokio::sync::watch::channel(Arc::new(state(true)));
    let mut notices = Notices::new(seen, env.state.change_feed.clone());
    let ctx = WatchContext {
        persist: env.persist.clone(),
        log_dir: None,
        machine: None,
        repo_root: None,
    };
    let toggles = &env.state.in_force;
    let mut schedule = Schedule::new(toggles.toggles().wright, &notices.state());
    let record = WorkerRecord::detached(watch::WORKER);
    let shutdown = env.state.shutdown();
    states.send_replace(Arc::new(state(false)));
    env.state
        .change_feed
        .record(RowChangedTable::RequestErrors, None);
    let mut run = |kind| watch::pass(&ctx, kind, &record);
    for _ in 0..turns {
        watch::step(
            &mut schedule,
            &mut notices,
            toggles,
            &record,
            &shutdown,
            &mut run,
        )
        .await;
    }
    record
}

async fn every_other_step(env: &Env, engine: Arc<FakeEngine>) -> anyhow::Result<Vec<WorkerRecord>> {
    let toggles = &env.state.in_force;
    let mut records = Vec::new();

    let record = WorkerRecord::detached(engineer::WORKER);
    let mut pass = EngineerPass {
        last_unavailable: &mut None,
        reconcile_due: &mut true,
        gate: &mut super::investigate::login::Gate { last_renew: None },
        record: &record,
    };
    assert!(engineer::pass_once(&env.state, &mut pass).await);
    records.push(record);

    let convo = Conversation {
        persist: env.persist.clone(),
        engine,
        steers: Arc::new(FakeSteers::default()),
    };
    let record = WorkerRecord::detached(conversation::worker::WORKER);
    conversation::worker::step(&convo, toggles, true, &record).await;
    records.push(record);

    let owners =
        Owners::from_state(&env.state).ok_or_else(|| anyhow::anyhow!("no remedies owners"))?;
    let record = WorkerRecord::detached(remedies::WORKER);
    remedies::step(&owners, toggles, &mut Wake::default(), &record).await;
    records.push(record);

    let record = WorkerRecord::detached(repair::WORKER);
    let mut worker = repair::Worker::new(&env.state, env.persist.clone());
    repair::step(&mut worker, toggles, &record).await;
    records.push(record);

    let record = WorkerRecord::detached(followups::WORKER);
    let mut worker = followups::Worker::new(env.persist.clone());
    followups::step(&mut worker, toggles, &record).await;
    records.push(record);
    Ok(records)
}

#[tokio::test]
async fn with_wright_off_changes_start_nothing() -> anyhow::Result<()> {
    let env = Env::boot().await?;
    env.waiting_work().await?;
    let before = env.rows().await?;
    env.switch(false);
    let engine = FakeEngine::answering(Vec::new());

    let mut records = vec![watch_turns(&env, 3).await];
    records.extend(every_other_step(&env, engine.clone()).await?);
    assert_eq!(records.len(), 6);
    for record in &records {
        assert_eq!(record.last_skip().as_deref(), Some("toggle_off"));
    }
    assert_eq!(engine.calls(), 0);
    assert_eq!(env.rows().await?, before);
    assert_eq!(before["reply_jobs"], "1");
    assert_eq!(before["findings"], "1");

    env.switch(true);
    let started = Instant::now();
    watch_turns(&env, 3).await;
    assert!(started.elapsed() < watch::TOGGLE_POLL);
    assert_ne!(env.rows().await?["check_runs"], before["check_runs"]);
    env.state.shutdown().cancel();
    env.db.cleanup().await
}
