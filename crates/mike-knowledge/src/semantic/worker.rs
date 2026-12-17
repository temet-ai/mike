use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService};
use crate::circuit_breaker::CircuitBreaker;
use crate::mike_state::InForce;
use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::semantic::{EmbedderRow, SemanticWindow};
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

use super::anchor_carry::{Carried, carry_anchors};
use super::builder::{BuildReport, Builder};
use super::config::SemanticConfig;
use super::drift_job::DriftRun;
use super::floor_watch::{FloorAnswer, FloorWatch};
use super::floors_job::FloorRun;
use super::knowledge_state::DriftAlarms;
use super::source_steps::{SourceStep, SourceSteps};
use super::tag_job::{group_weekly, tag_tick};
use super::turn_sweep::TurnSweep;
use super::{SemanticError, SemanticHandle, check};

const BREAKER_THRESHOLD: u32 = 3;
const BREAKER_BASE: Duration = Duration::from_secs(300);
const BREAKER_MAX: Duration = Duration::from_secs(3_600);
const DIRECTIVE_BATCH: i64 = 64;

pub const WORKER: WorkerSpec =
    WorkerSpec::new("semantic", Cadence::Every(Duration::from_secs(300)));

pub struct SemanticWorker {
    pub persist: PersistHandle,
    pub embedding: EmbeddingService,
    pub toggles: InForce,
    pub handle: SemanticHandle,
    pub alarms: Arc<dyn DriftAlarms>,
    pub base: crate::base_state::BaseState,
}

#[derive(Default)]
pub struct LoopState {
    last_snapshot: Option<(String, String, usize)>,
    last_check: Option<DateTime<Utc>>,
    turns: TurnSweep,
    breaker_was_open: bool,
    sources: SourceSteps,
    floors: FloorWatch,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TickReport {
    pub status: String,
    pub build: BuildReport,
    pub directives: u64,
    pub tagged: u64,
    pub floors_written: usize,
    pub drift_days: usize,
}

fn snapshot_key(c: &EmbeddingConfig) -> (String, String, usize) {
    (c.model.clone(), c.url.clone(), c.chunk_max_chars)
}

pub(super) fn older_than(t: Option<DateTime<Utc>>, hours: i64) -> bool {
    t.is_none_or(|t| Utc::now() - t > chrono::Duration::hours(hours))
}

pub fn floors_due(
    has_floors: bool,
    last_computed: Option<DateTime<Utc>>,
    last_attempt: Option<DateTime<Utc>>,
) -> bool {
    let recompute_hours = if has_floors { 24 * 7 } else { 24 };
    older_than(last_computed, recompute_hours) && older_than(last_attempt, 24)
}

fn log_skipped(e: &SemanticError) {
    tracing::debug!(error = %e, "semantic: tick skipped, embedding is disabled");
}

fn log_failed(e: &SemanticError) {
    tracing::warn!(error = %e, "semantic: tick failed");
}

fn log_carried(embedder: &str, carried: &Result<Carried, SemanticError>) {
    match carried {
        Ok(Carried { written: 0, .. }) => {}
        Ok(carried) => log_carry_count(embedder, carried.written),
        Err(e) => log_carry_error(e),
    }
}

fn log_carry_count(embedder: &str, carried: u64) {
    tracing::info!(
        carried,
        embedder,
        "semantic: anchors carried to the current embedder"
    );
}

fn log_carry_error(e: &SemanticError) {
    tracing::warn!(error = %e, "semantic: anchors could not be carried to the current embedder");
}

fn log_tick(result: &Result<TickReport, SemanticError>) {
    let Err(e) = result else { return };
    if e.is_embedding_disabled() {
        log_skipped(e);
    } else {
        log_failed(e);
    }
}

impl SemanticWorker {
    async fn read_config(&self) -> SemanticConfig {
        match self.persist.fetch_settings().await {
            Ok(rows) => SemanticConfig::from_rows(&rows),
            Err(e) => {
                tracing::warn!(error = %e, "semantic: settings read failed; using the last config");
                self.handle.config()
            }
        }
    }

    async fn embedder(
        &self,
        cfg: &SemanticConfig,
        state: &mut LoopState,
    ) -> Result<EmbedderRow, SemanticError> {
        if let Some(row) = check::gated_record(&self.persist, &self.embedding).await? {
            return Ok(row);
        }
        let snapshot = self.embedding.current_config();
        let changed = state.last_snapshot.as_ref() != Some(&snapshot_key(&snapshot));
        let due = changed || state.breaker_was_open || older_than(state.last_check, 24);
        if !due && let Some(row) = self.persist.knowledge().current_semantic_embedder().await? {
            return Ok(row);
        }
        let row =
            check::ensure_embedder(&self.persist, &self.embedding, cfg.allow_remote_embedding)
                .await?;
        state.last_snapshot = Some(snapshot_key(&snapshot));
        state.last_check = Some(Utc::now());
        state.breaker_was_open = false;
        Ok(row)
    }

    async fn floors_are_due(
        &self,
        embedder: &EmbedderRow,
        last_attempt: Option<DateTime<Utc>>,
        watch: &mut FloorWatch,
    ) -> Result<bool, SemanticError> {
        let key = &embedder.embedder_key;
        let now = Instant::now();
        if let FloorAnswer::Known(due) = watch.answer(key, last_attempt, now) {
            return Ok(due);
        }
        let has_floors = self
            .persist
            .knowledge()
            .semantic_key_has_floors(key)
            .await?;
        let last_computed = self
            .persist
            .knowledge()
            .semantic_floors_last_computed_at(key)
            .await?;
        watch.remember(key, has_floors, last_computed, now);
        Ok(floors_due(has_floors, last_computed, last_attempt))
    }

    async fn carry(&self, cfg: &SemanticConfig, embedder: &EmbedderRow, sources: &mut SourceSteps) {
        let feed = &self.base.change_feed;
        let key = &embedder.embedder_key;
        let now = Instant::now();
        if sources.nothing_new(SourceStep::Anchors, feed, key, now) {
            return;
        }
        let ticket = SourceSteps::ticket(feed);
        let carried = carry_anchors(
            &self.persist,
            &self.embedding,
            embedder,
            cfg.allow_remote_embedding,
        )
        .await;
        if let Ok(Carried { found, .. }) = carried {
            sources.settle(SourceStep::Anchors, ticket, key, found, now);
        }
        log_carried(key, &carried);
    }

    async fn directives(
        &self,
        builder: &Builder<'_>,
        sources: &mut SourceSteps,
    ) -> Result<u64, SemanticError> {
        let feed = &self.base.change_feed;
        let key = &builder.embedder.embedder_key;
        let now = Instant::now();
        if sources.nothing_new(SourceStep::Directives, feed, key, now) {
            return Ok(0);
        }
        let ticket = SourceSteps::ticket(feed);
        let built = builder.build_directives(DIRECTIVE_BATCH).await?;
        sources.settle(SourceStep::Directives, ticket, key, built.found, now);
        Ok(built.embedded)
    }

    async fn tag(
        &self,
        cfg: &SemanticConfig,
        embedder: &EmbedderRow,
        built: bool,
        sources: &mut SourceSteps,
    ) -> Result<u64, SemanticError> {
        let feed = &self.base.change_feed;
        let key = &embedder.embedder_key;
        let now = Instant::now();
        if built {
            sources.forget(SourceStep::Corrections);
        }
        if sources.nothing_new(SourceStep::Corrections, feed, key, now) {
            return Ok(0);
        }
        let ticket = SourceSteps::ticket(feed);
        let env = self.base.decision_env();
        let tagged = tag_tick(&self.persist, cfg, embedder, env.as_ref()).await?;
        if !tagged.no_floor {
            sources.settle(
                SourceStep::Corrections,
                ticket,
                key,
                tagged.corrections,
                now,
            );
        }
        Ok(tagged.written)
    }

    async fn build(
        &self,
        builder: &Builder<'_>,
        limit: i64,
        state: &mut LoopState,
    ) -> Result<BuildReport, SemanticError> {
        let feed = &self.base.change_feed;
        let key = &builder.embedder.embedder_key;
        let now = Instant::now();
        if state.turns.between_passes()
            && state.sources.nothing_new(SourceStep::Turns, feed, key, now)
        {
            return Ok(BuildReport::default());
        }
        let page = state.turns.page(key, SourceSteps::ticket(feed), Utc::now());
        let window = SemanticWindow {
            from: None,
            until: None,
            after_turn: page.after_turn,
            limit,
        };
        let build = builder
            .build_batch_since(&window, page.facts_built_from)
            .await?;
        if let Some(done) = state.turns.record(build.turns, build.last_turn) {
            state
                .sources
                .settle(SourceStep::Turns, done.ticket, key, done.found, now);
        }
        Ok(build)
    }

    async fn periodic(
        &self,
        cfg: &SemanticConfig,
        embedder: &EmbedderRow,
        report: &mut TickReport,
        state: &mut LoopState,
    ) -> Result<(), SemanticError> {
        let status = self.handle.load().status.clone();
        let weekly_due = older_than(status.last_weekly_run, 24 * 7);
        if self
            .floors_are_due(embedder, status.last_floor_attempt, &mut state.floors)
            .await?
        {
            self.handle
                .update(|s| s.status.last_floor_attempt = Some(Utc::now()));
            state.floors.forget();
            let run = FloorRun {
                persist: &self.persist,
                embedder,
                config: cfg,
                seed: "floors-v1",
                execute: true,
            };
            report.floors_written = run.compute_all().await?.len();
        }
        self.carry(cfg, embedder, &mut state.sources).await;
        let built = report.build.copied > 0 || report.build.embedded > 0;
        report.tagged = self.tag(cfg, embedder, built, &mut state.sources).await?;
        if older_than(status.last_daily_run, 24) {
            let run = DriftRun {
                persist: &self.persist,
                config: cfg,
                embedder,
                write: true,
            };
            let lines = run
                .day(Utc::now().date_naive() - chrono::Duration::days(1))
                .await?;
            self.alarms
                .raise(&self.persist, &embedder.embedder_key, &lines)
                .await?;
            report.drift_days = 1;
            self.handle
                .update(|s| s.status.last_daily_run = Some(Utc::now()));
        }
        if weekly_due {
            group_weekly(&self.persist, cfg, embedder, true).await?;
            self.handle
                .update(|s| s.status.last_weekly_run = Some(Utc::now()));
        }
        Ok(())
    }

    pub async fn tick(&self, state: &mut LoopState) -> Result<TickReport, SemanticError> {
        if !self.toggles.toggles().semantic_context {
            return Ok(TickReport {
                status: "disabled".to_owned(),
                ..TickReport::default()
            });
        }
        let cfg = self.read_config().await;
        self.handle.update(|s| s.config = cfg.clone());
        let embedder = self.embedder(&cfg, state).await?;
        self.handle
            .update(|s| s.status.embedder_key = Some(embedder.embedder_key.clone()));
        let builder = Builder {
            persist: &self.persist,
            embedding: &self.embedding,
            config: &cfg,
            embedder: &embedder,
        };
        let build = self.build(&builder, cfg.batch_turns, state).await?;
        let mut report = TickReport {
            status: if build.egress_blocked {
                "egress_blocked"
            } else {
                "ok"
            }
            .to_owned(),
            build,
            directives: self.directives(&builder, &mut state.sources).await?,
            ..TickReport::default()
        };
        self.periodic(&cfg, &embedder, &mut report, state).await?;
        Ok(report)
    }

    fn record(&self, result: &Result<TickReport, SemanticError>, breaker_open: bool) {
        self.handle.update(|s| {
            s.status.last_tick_at = Some(Utc::now());
            s.status.breaker_open = breaker_open;
            match result {
                Ok(r) => {
                    s.status.last_status = Some(r.status.clone());
                    s.status.last_error = None;
                }
                Err(e) => {
                    s.status.last_status = Some(e.status_code().to_owned());
                    s.status.last_error = Some(e.to_string());
                }
            }
        });
    }

    async fn guarded_tick(
        &self,
        state: &mut LoopState,
        breaker: &mut CircuitBreaker,
        worker: &WorkerRecord,
    ) {
        worker.started();
        let result = self.tick(state).await;
        let ok = !matches!(&result, Err(e) if e.trips_breaker());
        breaker.record(ok, Instant::now());
        self.record(&result, breaker.should_skip(Instant::now()));
        log_tick(&result);
        record_tick(worker, &result).await;
    }

    async fn run(self, shutdown: CancellationToken) {
        let worker = crate::worker_state::record(Some(&self.persist), WORKER).await;
        let mut state = LoopState::default();
        let mut breaker = CircuitBreaker::new(BREAKER_THRESHOLD, BREAKER_BASE, BREAKER_MAX);
        loop {
            let interval = Duration::from_secs(self.handle.config().sweep_interval_secs.max(60));
            if breaker.should_skip(Instant::now()) {
                state.breaker_was_open = true;
                worker.skipped(Skip::BreakerOpen);
            } else {
                self.guarded_tick(&mut state, &mut breaker, &worker).await;
            }
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(interval) => {}
            }
        }
    }
}

async fn record_tick(worker: &WorkerRecord, result: &Result<TickReport, SemanticError>) {
    let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
    match result {
        Ok(report) if report.status == "disabled" => worker.skipped(Skip::ToggleOff),
        Ok(report) => worker.ran(ran(report_is_empty(report))).await,
        Err(e) if e.is_embedding_disabled() => {
            worker.refused(Refusal::cannot_serve(e.to_string()));
        }
        Err(e) => worker.failed(&e.to_string(), ran(false)).await,
    }
}

fn report_is_empty(report: &TickReport) -> bool {
    report.build.turns == 0
        && report.build.copied == 0
        && report.build.embedded == 0
        && report.directives == 0
        && report.tagged == 0
        && report.floors_written == 0
        && report.drift_days == 0
}

pub fn spawn_semantic_worker(state: &KnowledgeState) {
    let Some(persist) = state.persist.clone() else {
        tracing::info!("semantic: not spawning, no persistence");
        return;
    };
    let worker = SemanticWorker {
        persist,
        embedding: state.embedding_service(),
        toggles: state.in_force.clone(),
        handle: state.semantic(),
        alarms: state.drift_alarms.clone(),
        base: state.base.clone(),
    };
    let shutdown = state.shutdown();
    state.tracker.spawn(worker.run(shutdown));
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn run_semantic_once(state: &KnowledgeState) -> anyhow::Result<TickReport> {
    let Some(persist) = state.persist.clone() else {
        anyhow::bail!("persistence is off");
    };
    let worker = SemanticWorker {
        persist,
        embedding: state.embedding_service(),
        toggles: state.in_force.clone(),
        handle: state.semantic(),
        alarms: state.drift_alarms.clone(),
        base: state.base.clone(),
    };
    Ok(worker.tick(&mut LoopState::default()).await?)
}
