use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::analysis::embeddings::{EmbeddingConfig, EmbeddingService, RecordStatus};
use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::semantic::VectorModelRow;

use super::check::{RecordCheck, check_record, verified_record};
use super::{SemanticError, SemanticHandle};

pub const SWEEP: Duration = Duration::from_secs(900);
const SWEEP_WHEN_NOTHING_IS_OWED: Duration = Duration::from_secs(3_600);
const PASS: Duration = Duration::from_secs(60);
const RECHECK_OPEN: Duration = Duration::from_secs(24 * 3_600);

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RecordReport {
    pub checked_at: Option<DateTime<Utc>>,
    pub outcome: Option<String>,
    pub error: Option<String>,
    pub sampled_at: Option<DateTime<Utc>>,
    pub sample_error: Option<String>,
    pub vector_models: Vec<VectorModelRow>,
}

#[derive(Debug, Default)]
pub struct RecordLoop {
    last_check: Option<Instant>,
    last_sample: Option<Instant>,
    sampled_record: Option<i64>,
}

pub struct RecordWorker {
    pub persist: PersistHandle,
    pub embedding: EmbeddingService,
    pub handle: SemanticHandle,
}

fn elapsed(since: Option<Instant>, at_least: Duration) -> bool {
    since.is_none_or(|t| t.elapsed() >= at_least)
}

pub(super) fn sample_every(last: &RecordReport) -> Duration {
    let is_owed = last.vector_models.iter().any(|row| row.rows_owed > 0);
    if is_owed || last.sample_error.is_some() {
        SWEEP
    } else {
        SWEEP_WHEN_NOTHING_IS_OWED
    }
}

impl RecordWorker {
    pub async fn pass(&self, state: &mut RecordLoop) {
        let current = self.current_record_id().await;
        if self.check_due(state, current) {
            self.check().await;
            state.last_check = Some(Instant::now());
        }
        let current = self.current_record_id().await;
        let every = sample_every(&self.handle.load().record);
        if elapsed(state.last_sample, every) || state.sampled_record != current {
            self.sample().await;
            state.last_sample = Some(Instant::now());
            state.sampled_record = current;
        }
    }

    async fn current_record_id(&self) -> Option<i64> {
        match self.persist.knowledge().current_semantic_embedder().await {
            Ok(row) => row.map(|r| r.id),
            Err(error) => {
                tracing::warn!(%error, "embedding record: reading the model of record failed");
                None
            }
        }
    }

    fn check_due(&self, state: &RecordLoop, current: Option<i64>) -> bool {
        if !self.embedding.current_config().enabled {
            return false;
        }
        match self.embedding.record_status() {
            RecordStatus::Verified(record) => {
                current != Some(record.record_id) || elapsed(state.last_check, RECHECK_OPEN)
            }
            _ => true,
        }
    }

    pub async fn check(&self) {
        let (outcome, error) = match check_record(&self.persist, &self.embedding).await {
            Ok((config, checked)) => self.apply(&config, checked),
            Err(error) => self.refuse_unchecked(&error),
        };
        self.handle.update(|s| {
            s.record.checked_at = Some(Utc::now());
            s.record.outcome = Some(outcome.to_owned());
            s.record.error.clone_from(&error);
        });
    }

    fn apply(
        &self,
        config: &EmbeddingConfig,
        checked: RecordCheck,
    ) -> (&'static str, Option<String>) {
        match checked {
            RecordCheck::Verified(row) => {
                self.embedding
                    .record_verified(verified_record(&row, config));
                ("verified", None)
            }
            RecordCheck::Adopted(row) => {
                log_adopted(&row.model, &row.embedder_key);
                self.embedding
                    .record_verified(verified_record(&row, config));
                ("adopted", None)
            }
            RecordCheck::OffRecord { reason, .. } => {
                let reason = reason.to_string();
                log_off_record(&reason);
                self.embedding.record_refused(reason.clone());
                ("off_record", Some(reason))
            }
        }
    }

    fn refuse_unchecked(&self, error: &SemanticError) -> (&'static str, Option<String>) {
        let reason = format!("the model of record could not be checked: {error}");
        tracing::warn!(%error, "embedding record: check failed");
        self.embedding.record_refused(reason.clone());
        ("check_failed", Some(reason))
    }

    pub async fn sample(&self) {
        let rows = self.persist.knowledge().vector_model_rows().await;
        self.handle.update(|s| {
            s.record.sampled_at = Some(Utc::now());
            match &rows {
                Ok(rows) => {
                    s.record.vector_models.clone_from(rows);
                    s.record.sample_error = None;
                }
                Err(error) => s.record.sample_error = Some(error.to_string()),
            }
        });
    }

    async fn run(self, shutdown: CancellationToken) {
        let mut state = RecordLoop::default();
        loop {
            self.pass(&mut state).await;
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(PASS) => {}
            }
        }
    }
}

fn log_adopted(model: &str, key: &str) {
    tracing::info!(
        model,
        key,
        "embedding record: adopted a new model of record"
    );
}

fn log_off_record(reason: &str) {
    tracing::warn!(
        reason,
        "embedding record: this machine is off the model of record and writes no vectors"
    );
}

pub fn spawn_record_worker(state: &KnowledgeState) {
    let Some(persist) = state.persist.clone() else {
        tracing::info!("embedding record: not spawning, no persistence");
        return;
    };
    let embedding = state.embedding_service();
    embedding.attach_record_gate();
    let worker = RecordWorker {
        persist,
        embedding,
        handle: state.semantic(),
    };
    let shutdown = state.shutdown();
    state.tracker.spawn(worker.run(shutdown));
}
