use std::time::Duration;

use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::extract::signals::{prime_request, session_project};
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::refresh::PROJECT_LOCATIONS;
use crate::store::persistence::project_state::session_map::{Placement, Unknown};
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

    assert_eq!(state.session_places.get(&session), None);
    assert_eq!(session_project(&state, &session).await, Some(project));
    persist(&state)?.pool().close().await;
    assert_eq!(session_project(&state, &session).await, Some(project));
    state.session_places.forget(&session);
    let outcome = state
        .session_places
        .resolve(
            state.persist(),
            &session,
            tokio::time::Instant::now() + WAIT,
        )
        .await;
    assert_eq!(outcome, Placement::Unknown(Unknown::Unavailable));
    assert_eq!(state.session_places.get(&session), None);
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

use crate::proxy::engine::mutation_stages::{
    MutationOutcome, MutationStageParams, run_mutation_stages,
};
use crate::proxy::engine::state_prime::filter_replay::{append_rule, claude_code_body};

fn install_project_rules(state: &AppState, a: i64, b: i64) {
    let mut chosen = append_rule(783);
    chosen.project_id = Some(a);
    chosen.text = Some(" PROJECT-A".into());
    let mut other = append_rule(784);
    other.project_id = Some(b);
    other.text = Some(" PROJECT-B".into());
    let mut global = append_rule(785);
    global.value = "here".into();
    global.text = Some(" GLOBAL".into());
    state
        .filter_config
        .store(std::sync::Arc::new(crate::filter::FilterConfig {
            rules: vec![chosen, other, global],
        }));
}

struct Request {
    body: bytes::Bytes,
    signals: crate::extract::signals::RequestSignals,
}

impl Request {
    async fn new(state: &AppState, session: &str, cwd: &str) -> anyhow::Result<Self> {
        let body = claude_code_body();
        let mut signals =
            crate::proxy::engine::state_prime::request_signals(state, session, &body).await?;
        signals.cwd = cwd.to_owned();
        signals.turn_origin = crate::extract::request::TurnOrigin::PrimaryFirst;
        assert_eq!(signals.session_id, session);
        Ok(Self { body, signals })
    }

    async fn shape(&self, state: &AppState) -> MutationOutcome {
        let toggles = state.resolve_session_toggles(&self.signals.session_id);
        run_mutation_stages(MutationStageParams {
            state,
            body_bytes: &self.body,
            session_toggles: &toggles,
            signals: &self.signals,
            request_id: crate::store::models::RequestId::next(),
        })
        .await
    }
}

fn assert_delivery(outcome: &MutationOutcome, expected: Option<(i64, i64)>) {
    let rule = expected.map(|(_, rule)| rule);
    assert_eq!(
        outcome.place.map(|p| p.project_id),
        expected.map(|(p, _)| p)
    );
    assert_eq!(
        outcome.firing_rule_ids,
        rule.into_iter().chain([785]).collect::<Vec<_>>()
    );
    let guidance = match rule {
        Some(783) => "project guidance PROJECT-A here GLOBAL",
        Some(784) => "project guidance PROJECT-B here GLOBAL",
        _ => "project guidance here GLOBAL",
    };
    let expected_body =
        String::from_utf8_lossy(&claude_code_body()).replace("project guidance here", guidance);
    assert_eq!(outcome.post_filter_body.as_ref(), expected_body.as_bytes());
}

#[tokio::test]
async fn new_session_waits_for_committed_placement() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("mike").await?;
    seeded.location(project, "mike").await?;
    let state = seeded.boot().await?;
    let session = Uuid::new_v4().to_string();
    let cwd = seeded.root("mike/sub");
    install_project_rules(&state, seeded.project("other").await?, project);
    let request = Request::new(&state, &session, &cwd).await?;
    assert_delivery(&request.shape(&state).await, None);
    assert_eq!(
        state
            .session_places
            .resolve(
                state.persist(),
                &session,
                tokio::time::Instant::now() + WAIT
            )
            .await,
        Placement::Absent
    );
    assert_eq!(state.session_places.get(&session), None);
    let registered = crate::proxy::engine::workspace_register::await_workspace_registration(
        &state, &session, &cwd,
    )
    .await
    .ok_or_else(|| anyhow::anyhow!("registration failed"))?;
    assert_eq!(registered.project_id, project);
    assert_delivery(&request.shape(&state).await, Some((project, 784)));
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
async fn cold_operator_project_wins_over_cwd_even_with_warm_memos() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("chosen").await?;
    let other = seeded.project("elsewhere").await?;
    seeded.location(other, "elsewhere").await?;
    let cwd = seeded.root("elsewhere/sub");
    let session = seeded.session(project, 31).await?;
    let state = seeded.boot().await?;
    assert_eq!(
        persist(&state)?
            .location_index()
            .locate(&cwd, None)
            .map(|l| l.project_id),
        Some(other)
    );
    install_project_rules(&state, project, other);
    let request = Request::new(&state, &session, &cwd).await?;
    crate::state_store::session_memos().fill_boot(
        Vec::new(),
        std::slice::from_ref(&session),
        Default::default(),
    );
    assert_eq!(
        prime_request(&state, &session).await.0,
        crate::state_store::Primed::Already
    );
    let work: i64 = sqlx::query_scalar("INSERT INTO state.session_work
        (session_id,actor_kind,actor_instance,purpose,due_at,input_closed_at,pending_generation,processed_generation)
        SELECT id,'placement','local','eviction',now(),now(),7,4 FROM sessions.sessions WHERE session_uuid=$1
        RETURNING id").bind(Uuid::parse_str(&session)?).fetch_one(seeded.seed.pool()).await?;
    for _ in 0..10000 {
        state.session_places.set(Uuid::new_v4().to_string(), other);
    }
    assert!(state.session_places.len() <= 2048);
    assert_eq!(state.session_places.get(&session), None);
    let outcome = request.shape(&state).await;
    assert_delivery(&outcome, Some((project, 783)));
    assert_eq!(
        outcome.place,
        Some(crate::store::persistence::session_tree::RequestPlace {
            project_id: project,
            location_uuid: None,
        })
    );
    assert_eq!(state.session_places.get(&session), Some(project));
    let progress: (i64, i64) = sqlx::query_as(
        "SELECT pending_generation,processed_generation FROM state.session_work WHERE id=$1",
    )
    .bind(work)
    .fetch_one(seeded.seed.pool())
    .await?;
    assert_eq!(progress, (7, 4));
    stalled_placement_uses_only_the_memo_deadline(&seeded, &state, &request, project).await?;
    assert_eq!(session_project(&state, &session).await, Some(project));
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

async fn stalled_placement_uses_only_the_memo_deadline(
    seeded: &Seeded,
    state: &AppState,
    request: &Request,
    project: i64,
) -> anyhow::Result<()> {
    use crate::proxy::engine::state_prime::Stalls;
    use crate::state_store::session_memos;
    use tokio::time::Instant;
    let session = &request.signals.session_id;
    let cold = Uuid::new_v4().to_string();
    let cold_request = Request::new(state, &cold, &request.signals.cwd).await?;
    assert_eq!(request.body, cold_request.body);
    let mut tx = seeded.seed.pool().begin().await?;
    sqlx::query("LOCK TABLE sessions.sessions IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    state.session_places.forget(session);
    session_memos().install_source(std::sync::Arc::new(Stalls));
    assert!(session_memos().is_known(session));
    let late = state
        .session_places
        .resolve(state.persist(), session, Instant::now() + WAIT);
    tokio::pin!(late);
    assert!(futures::poll!(late.as_mut()).is_pending());
    tokio::time::pause();
    let start = Instant::now();
    let release_after_prime = async {
        measure_stalled_prime(state, &cold, session, start).await;
        tx.rollback().await?;
        assert_eq!(late.await.place().map(|p| p.project_id), Some(project));
        anyhow::Ok(())
    };
    let (cold_body, warm_body, timing) = tokio::join!(
        biased;
        cold_request.shape(state),
        request.shape(state),
        release_after_prime,
    );
    timing?;
    assert_delivery(&cold_body, None);
    assert_delivery(&warm_body, None);
    assert_delivery(&request.shape(state).await, Some((project, 783)));
    Ok(())
}

async fn measure_stalled_prime(
    state: &AppState,
    cold: &str,
    session: &str,
    start: tokio::time::Instant,
) {
    use crate::state_store::{Primed, REQUEST_PRIME_BUDGET};
    let deadline = start + REQUEST_PRIME_BUDGET;
    let (stalled, warm, lookup) = tokio::join!(
        prime_request(state, cold),
        prime_request(state, session),
        state
            .session_places
            .resolve(state.persist(), session, deadline),
    );
    let elapsed = start.elapsed();
    tokio::time::resume();
    assert_eq!(stalled, (Primed::TimedOut, None));
    assert_eq!(warm, (Primed::Already, None));
    assert_eq!(lookup, Placement::Unknown(Unknown::Timeout));
    assert_eq!(state.session_places.get(session), None);
    eprintln!("Cold and warm placement priming took {elapsed:?} on the controlled clock");
    assert_eq!(REQUEST_PRIME_BUDGET, Duration::from_millis(50));
    assert!(
        elapsed >= REQUEST_PRIME_BUDGET
            && elapsed <= REQUEST_PRIME_BUDGET + Duration::from_millis(1),
        "placement priming took {elapsed:?}"
    );
}
