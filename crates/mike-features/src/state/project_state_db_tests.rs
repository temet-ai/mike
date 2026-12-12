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

#[tokio::test]
async fn new_session_waits_for_committed_placement() -> anyhow::Result<()> {
    let seeded = Seeded::new().await?;
    let project = seeded.project("mike").await?;
    seeded.location(project, "mike").await?;
    let state = seeded.boot().await?;
    let session = Uuid::new_v4().to_string();
    let cwd = seeded.root("mike/sub");
    let outcome = state
        .session_places
        .resolve(
            state.persist(),
            &session,
            tokio::time::Instant::now() + WAIT,
        )
        .await;
    assert_eq!(outcome, Placement::Absent);
    assert_eq!(state.session_places.get(&session), None);
    let registered = crate::proxy::engine::workspace_register::await_workspace_registration(
        &state, &session, &cwd,
    )
    .await
    .ok_or_else(|| anyhow::anyhow!("registration failed"))?;
    assert_eq!(registered.project_id, project);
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
    use crate::proxy::engine::mutation_stages::{MutationStageParams, run_mutation_stages};
    use crate::store::models::RequestId;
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
    use crate::proxy::engine::state_prime::filter_replay::{append_rule, claude_code_body};
    let body = claude_code_body();
    let mut chosen = append_rule(783);
    chosen.project_id = Some(project);
    let mut wrong = append_rule(784);
    wrong.project_id = Some(other);
    state
        .filter_config
        .store(std::sync::Arc::new(crate::filter::FilterConfig {
            rules: vec![chosen, wrong],
        }));
    let mut signals =
        crate::proxy::engine::state_prime::request_signals(&state, &session, &body).await?;
    signals.cwd = cwd;
    signals.turn_origin = crate::extract::request::TurnOrigin::PrimaryFirst;
    assert_eq!(signals.session_id, session);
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
    let toggles = state.resolve_session_toggles(&session);
    let outcome = run_mutation_stages(MutationStageParams {
        state: &state,
        body_bytes: &body,
        session_toggles: &toggles,
        signals: &signals,
        request_id: RequestId::next(),
    })
    .await;
    assert_eq!(outcome.firing_rule_ids, vec![783]);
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
    stalled_placement_uses_only_the_memo_deadline(&seeded, &state, &session).await?;
    assert_eq!(state.session_places.get(&session), None);
    assert_eq!(session_project(&state, &session).await, Some(project));
    state.shutdown().cancel();
    seeded.db.cleanup().await
}

async fn stalled_placement_uses_only_the_memo_deadline(
    seeded: &Seeded,
    state: &AppState,
    session: &str,
) -> anyhow::Result<()> {
    use crate::proxy::engine::state_prime::Stalls;
    use crate::state_store::{Primed, REQUEST_PRIME_BUDGET, session_memos};
    use tokio::time::Instant;
    let mut tx = seeded.seed.pool().begin().await?;
    sqlx::query("LOCK TABLE sessions.sessions IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    state.session_places.forget(session);
    session_memos().install_source(std::sync::Arc::new(Stalls));
    let cold = Uuid::new_v4().to_string();
    tokio::time::pause();
    let start = Instant::now();
    let deadline = start + REQUEST_PRIME_BUDGET;
    let (stalled, warm, lookup) = tokio::join!(
        prime_request(state, &cold),
        prime_request(state, session),
        state
            .session_places
            .resolve(state.persist(), session, deadline),
    );
    let elapsed = start.elapsed();
    tokio::time::resume();
    tx.rollback().await?;
    assert_eq!(stalled, (Primed::TimedOut, None));
    assert_eq!(warm, (Primed::Already, None));
    assert_eq!(lookup, Placement::Unknown(Unknown::Timeout));
    assert!(
        elapsed >= REQUEST_PRIME_BUDGET
            && elapsed <= REQUEST_PRIME_BUDGET + Duration::from_millis(1)
    );
    Ok(())
}
