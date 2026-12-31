use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use uuid::Uuid;

use super::spec::{Cadence, DueReason, WorkerSpec};
use super::{Ran, RunResult, WorkerRecord, record};
use crate::mike_state::failing::{PassKind, WorkerFailing};
use crate::mike_state::{Fact, Local, cache, evaluate};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::PgStateSink;
use crate::store::persistence::state::repeated_failures::RepeatedFailure;
use crate::store::persistence::state::workers::WorkerRow;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_machine};

const TIMEOUT: &str = "canceling statement due to statement timeout at line 3523";

const QUEUED: WorkerSpec = WorkerSpec::new(
    "test_failing_queued_worker",
    Cadence::Every(Duration::from_secs(300)),
);

const AWAITED: WorkerSpec = WorkerSpec::new(
    "test_failing_awaited_worker",
    Cadence::Every(Duration::from_secs(6 * 3600)),
);

struct Fixture {
    persist: PersistHandle,
    machine: Uuid,
    _db: TestDbHandle,
}

impl Fixture {
    async fn new() -> anyhow::Result<Self> {
        let Some(db) = acquire_ephemeral_db().await? else {
            anyhow::bail!("MIKE_TEST_ADMIN_URL required");
        };
        let persist = PersistHandle::connect(&db.database_url).await?;
        let machine = seed_machine(&persist.pool, Uuid::new_v4()).await?;
        persist.set_host_machine(machine);
        let boot: i64 = sqlx::query_scalar(
            "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at,
                                      expected_workers)
             VALUES ($1, $2, 'shared', now(), $3) RETURNING id",
        )
        .bind(machine)
        .bind(Uuid::new_v4())
        .bind([QUEUED.name, AWAITED.name].as_slice())
        .fetch_one(&persist.pool)
        .await?;
        crate::mike_state::set_current_boot(boot);
        crate::state_store::queue().set_accepting(true);
        Ok(Self {
            persist,
            machine,
            _db: db,
        })
    }

    async fn failed_before(
        &self,
        spec: WorkerSpec,
        kinds: &[PassKind],
        minutes_ago: &[i64],
    ) -> anyhow::Result<WorkerRecord> {
        let mut failing = WorkerFailing::default();
        for ago in minutes_ago {
            for kind in kinds {
                failing.finished(*kind, Some(TIMEOUT), minutes_before_now(*ago));
            }
        }
        let row = WorkerRow {
            failing,
            last_finished_at: minutes_ago.last().map(|ago| minutes_before_now(*ago)),
            ..super::record::blank_row(&spec)
        };
        self.persist
            .upsert_worker_rows(self.machine, &[row])
            .await?;
        Ok(self.opened(spec).await)
    }

    async fn opened(&self, spec: WorkerSpec) -> WorkerRecord {
        record(Some(&self.persist), spec).await
    }

    async fn now(&self) -> anyhow::Result<(Vec<RepeatedFailure>, Vec<Fact>)> {
        let sink = PgStateSink {
            persist: self.persist.clone(),
            machine: self.machine,
        };
        crate::state_store::writer::flush_once(crate::state_store::queue(), &sink, true).await;
        let state = cache::read(&self.persist, Some(self.machine)).await?;
        let notices = evaluate(&state, &Local::default(), Utc::now())
            .notices
            .into_iter()
            .filter(|fact| fact.id == "worker_failing")
            .collect();
        Ok((state.failing.rows, notices))
    }
}

fn minutes_before_now(minutes: i64) -> DateTime<Utc> {
    super::record::now_micros() - TimeDelta::minutes(minutes)
}

fn scheduled() -> Ran {
    Ran::scheduled(false, DueReason::Scheduled)
}

fn useful_with_an_error() -> RunResult {
    RunResult {
        useful: true,
        error: Some(TIMEOUT.replace("3523", "87")),
        ..RunResult::default()
    }
}

#[tokio::test]
async fn a_failed_scheduled_pass_outlives_a_good_event_pass() -> anyhow::Result<()> {
    let fixture = Fixture::new().await?;
    for spec in [QUEUED, AWAITED] {
        let worker = fixture
            .failed_before(spec, &[PassKind::Scheduled], &[90, 40])
            .await?;
        worker.ran_with(useful_with_an_error(), scheduled()).await;
        assert_eq!(worker.row().last_outcome.as_deref(), Some("ran"));
        worker.ran(Ran::event(false)).await;
        assert_eq!(worker.row().last_error, None);
        let (rows, notices) = fixture.now().await?;
        assert_eq!(notices.len(), 1, "{}: {rows:?}", spec.name);
        assert_eq!(rows[0].passes[0].reasons[0].times, 3);

        let reopened = fixture.opened(spec).await;
        reopened.ran(Ran::event(true)).await;
        assert_eq!(fixture.now().await?.1.len(), 1, "after a restart");

        reopened
            .ran(Ran::scheduled(true, DueReason::Scheduled))
            .await;
        let (rows, notices) = fixture.now().await?;
        assert!(rows.is_empty() && notices.is_empty(), "{rows:?}");
    }
    Ok(())
}

#[tokio::test]
async fn three_unrelated_worker_errors_make_no_notice() -> anyhow::Result<()> {
    let fixture = Fixture::new().await?;
    let worker = fixture
        .failed_before(AWAITED, &[PassKind::Scheduled], &[90])
        .await?;
    worker.failed("connection refused", scheduled()).await;
    worker.failed("no such table", scheduled()).await;
    let (rows, notices) = fixture.now().await?;
    assert!(rows.is_empty() && notices.is_empty(), "{rows:?}");
    Ok(())
}

#[tokio::test]
async fn one_worker_error_three_times_makes_one_notice() -> anyhow::Result<()> {
    let fixture = Fixture::new().await?;
    let worker = fixture
        .failed_before(AWAITED, &[PassKind::Scheduled], &[90, 40])
        .await?;
    let since = worker.row().failing.scheduled.and_then(|f| f.first_at);
    assert!(fixture.now().await?.1.is_empty(), "two are not enough");
    worker.failed(TIMEOUT, scheduled()).await;
    for different in [false, true] {
        if different {
            worker.failed("no such table", scheduled()).await;
        }
        let (rows, notices) = fixture.now().await?;
        assert_eq!((rows.len(), notices.len()), (1, 1), "{rows:?}");
        let pass = &rows[0].passes[0];
        assert_eq!(
            (pass.reasons[0].times, Some(pass.reasons[0].since)),
            (3, since)
        );
        assert_eq!(pass.differing_latest.len(), usize::from(different));
        assert!(
            notices[0].detail.contains("3 times in a row") && notices[0].detail.contains(TIMEOUT),
            "{}",
            notices[0].detail
        );
        assert_eq!(
            notices[0].href,
            Some(format!("/machines#{}", rows[0].anchor))
        );
        assert!(!notices[0].counts(), "it does not affect sessions");
    }
    worker.ran(scheduled()).await;
    assert!(fixture.now().await?.1.is_empty());
    Ok(())
}

#[tokio::test]
async fn both_kinds_of_one_worker_make_one_notice() -> anyhow::Result<()> {
    let fixture = Fixture::new().await?;
    let kinds = [PassKind::Scheduled, PassKind::Event];
    let worker = fixture.failed_before(AWAITED, &kinds, &[90, 40]).await?;
    worker.failed(TIMEOUT, scheduled()).await;
    worker.failed(TIMEOUT, Ran::event(false)).await;
    let shown = |rows: &[RepeatedFailure]| -> Vec<Option<PassKind>> {
        rows.iter()
            .flat_map(|row| row.passes.iter().map(|pass| pass.pass))
            .collect()
    };
    let (rows, notices) = fixture.now().await?;
    assert_eq!((rows.len(), notices.len()), (1, 1), "{rows:?}");
    assert_eq!(shown(&rows), kinds.map(Some));
    assert!(
        notices[0].detail.contains("scheduled passes")
            && notices[0].detail.contains("event passes")
    );

    worker.ran(scheduled()).await;
    let (rows, notices) = fixture.now().await?;
    assert_eq!((rows.len(), notices.len()), (1, 1), "{rows:?}");
    assert_eq!(shown(&rows), [Some(PassKind::Event)]);

    worker.ran(Ran::event(false)).await;
    assert!(fixture.now().await?.1.is_empty());
    Ok(())
}
