use super::knowledge_gate::{nothing_to_embed, rest_until_due};
use super::knowledge_key::{LEASE_ROLE, rekey_url_keyed_rows};
pub use super::knowledge_key::{model_key, model_keys};
use super::knowledge_report::{KnowledgeSweepReport, SweepTally, publish};
use super::knowledge_settings::KnowledgeSweepSettings;
use crate::analysis::{EmbeddingService, embeddings::chunk_text};
use crate::circuit_breaker::CircuitBreaker;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::{
    PersistError, PersistHandle, project_knowledge::KnowledgeEmbeddingSource,
};
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};
use serde_json::json;
use std::time::{Duration, Instant};

pub fn valid_vector(vector: &[f32], dim: usize) -> bool {
    vector.len() == dim && vector.iter().all(|v| v.is_finite()) && vector.iter().any(|v| *v != 0.0)
}

pub async fn sweep(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &mut CircuitBreaker,
) -> Result<Option<KnowledgeSweepReport>, PersistError> {
    Ok(sweep_tally(persist, service, breaker)
        .await?
        .map(|(model, tally)| tally.report(&model, chrono::Utc::now())))
}

async fn sweep_tally(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &mut CircuitBreaker,
) -> Result<Option<(String, SweepTally)>, PersistError> {
    if !service.is_available() || breaker.should_skip(Instant::now()) {
        return Ok(None);
    }
    let model = model_key(service);
    let settings = KnowledgeSweepSettings::load(persist).await;
    let mut tally = SweepTally::default();
    sweep_rounds(persist, service, breaker, &model, &mut tally, &settings).await?;
    Ok(Some((model, tally)))
}

async fn sweep_rounds(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &mut CircuitBreaker,
    model: &str,
    tally: &mut SweepTally,
    settings: &KnowledgeSweepSettings,
) -> Result<(), PersistError> {
    let started = Instant::now();
    while started.elapsed() < settings.budget {
        let pending = persist
            .knowledge()
            .pending_knowledge_embeddings_limited(settings.batch_sources)
            .await?;
        tally.read(pending.picked);
        if pending.picked == 0 {
            break;
        }
        let sources = pending.sources;
        for (index, window) in sources.chunks(settings.concurrency).enumerate() {
            if breaker.should_skip(Instant::now()) || started.elapsed() >= settings.budget {
                tally.stopped_with(sources.len() - index * settings.concurrency);
                return Ok(());
            }
            let window = unserved(persist, window, model, tally).await;
            let results = futures::future::join_all(window.iter().map(|source| {
                embed_source(persist, service, source, model, settings.chunks_per_call)
            }))
            .await;
            for (source, result) in window.iter().zip(results) {
                record_outcome(persist, breaker, source, model, tally, result).await?;
            }
        }
    }
    Ok(())
}

async fn unserved<'a>(
    persist: &PersistHandle,
    window: &'a [KnowledgeEmbeddingSource],
    model: &str,
    tally: &mut SweepTally,
) -> Vec<&'a KnowledgeEmbeddingSource> {
    let artifacts: Vec<i64> = window
        .iter()
        .filter(|source| source.source_kind == "artifact")
        .map(|source| source.item_id)
        .collect();
    let served = match persist
        .knowledge()
        .share_twin_knowledge_embeddings(&artifacts, model)
        .await
    {
        Ok(served) => served,
        Err(error) => {
            tracing::warn!(%error, "knowledge twin sharing failed; embedding the items instead");
            Vec::new()
        }
    };
    for _ in &served {
        tally.embedded();
    }
    window
        .iter()
        .filter(|source| !served.contains(&source.item_id))
        .collect()
}

async fn record_outcome(
    persist: &PersistHandle,
    breaker: &mut CircuitBreaker,
    source: &KnowledgeEmbeddingSource,
    model: &str,
    tally: &mut SweepTally,
    result: Result<(), String>,
) -> Result<(), PersistError> {
    match result {
        Ok(()) => {
            breaker.record(true, Instant::now());
            tally.embedded();
        }
        Err(error) => {
            breaker.record(!error.starts_with("[transient]"), Instant::now());
            persist
                .knowledge()
                .fail_knowledge_embedding(source, model, &error)
                .await?;
            tally.failed();
            tracing::warn!(reference = %source.reference, %error, "knowledge embedding failed; persisted exponential backoff");
        }
    }
    Ok(())
}

async fn embed_source(
    persist: &PersistHandle,
    service: &EmbeddingService,
    source: &KnowledgeEmbeddingSource,
    model: &str,
    chunks_per_call: usize,
) -> Result<(), String> {
    let hash = source_hash(source, model, service.chunk_max_chars());
    let kept = persist
        .knowledge()
        .keep_unchanged_knowledge_embedding(source, model, &hash)
        .await
        .map_err(|e| format!("[transient] {e}"))?;
    if kept {
        return Ok(());
    }
    let texts = chunk_text(&source.body, service.chunk_max_chars());
    let mut records = Vec::new();
    for batch in texts.chunks(chunks_per_call) {
        let request = service.embed_titled_chunks(&source.header, batch);
        let vectors = tokio::time::timeout(Duration::from_secs(30), request)
            .await
            .map_err(|_| "[transient] embedding request timed out".to_string())?
            .map_err(classify_embedding_error)?;
        if model_key(service) != model {
            return Err("[transient] Embedding configuration changed during collection".into());
        }
        for (text, vector) in batch.iter().zip(vectors) {
            if !valid_vector(&vector, service.dim()) {
                return Err("[permanent] Invalid embedding vector".into());
            }
            records.push(json!({"ordinal":records.len(),"body":text,
                "embedding":crate::store::operator_turns::vector_to_text_literal(&vector)}));
        }
    }
    persist
        .knowledge()
        .save_knowledge_embeddings(source, model, &hash, json!(records))
        .await
        .map_err(|e| format!("[transient] {e}"))
}

pub fn source_hash(source: &KnowledgeEmbeddingSource, model: &str, chunk_max: usize) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for part in [model, &chunk_max.to_string(), &source.header, &source.body] {
        digest.update(part.len().to_le_bytes());
        digest.update(part.as_bytes());
    }
    format!("sha256:{}", hex::encode(digest.finalize()))
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn sweep_if_leader(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &mut CircuitBreaker,
) -> Result<bool, PersistError> {
    let interval = KnowledgeSweepSettings::load(persist).await.interval;
    let sweep = lead_sweep(
        persist,
        service,
        breaker,
        &mut SweepUpkeep::default(),
        interval,
    )
    .await?;
    Ok(sweep.led())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sweep {
    Led,
    StoodDown(Refusal),
}

impl Sweep {
    #[cfg(any(test, feature = "test-seams"))]
    pub(super) fn led(&self) -> bool {
        matches!(self, Self::Led)
    }
}

async fn admitted(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &CircuitBreaker,
    lease_interval: Duration,
) -> Result<(), Refusal> {
    if let Some(reason) = service.unavailable_reason() {
        return Err(Refusal::cannot_serve(reason));
    }
    if breaker.should_skip(Instant::now()) {
        return Err(Skip::BreakerOpen.into());
    }
    persist
        .worker_role_admission(LEASE_ROLE, lease_interval)
        .await
}

pub const RECONCILE_EVERY: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Default)]
pub struct SweepUpkeep {
    reconciled: Option<Instant>,
    marked_model: Option<String>,
}

impl SweepUpkeep {
    #[cfg(test)]
    pub(super) fn reconciled_at(&self) -> Option<Instant> {
        self.reconciled
    }

    fn stand_down(&mut self) {
        self.marked_model = None;
    }
}

pub(super) async fn lead_sweep(
    persist: &PersistHandle,
    service: &EmbeddingService,
    breaker: &mut CircuitBreaker,
    upkeep: &mut SweepUpkeep,
    lease_interval: Duration,
) -> Result<Sweep, PersistError> {
    if let Err(refusal) = admitted(persist, service, breaker, lease_interval).await {
        upkeep.stand_down();
        return Ok(Sweep::StoodDown(refusal));
    }
    let wrote = keep_items_current(persist, service, upkeep).await?;
    let now = chrono::Utc::now();
    if !wrote && nothing_to_embed(persist, now) {
        publish(SweepTally::default().report(&model_key(service), now));
        return Ok(Sweep::Led);
    }
    let ticket = persist.fresh_ticket();
    if let Some((model, tally)) = sweep_tally(persist, service, breaker).await? {
        if tally.drained() {
            rest_until_due(persist, ticket, now).await?;
        }
        publish(tally.report(&model, chrono::Utc::now()));
    }
    Ok(Sweep::Led)
}

async fn keep_items_current(
    persist: &PersistHandle,
    service: &EmbeddingService,
    upkeep: &mut SweepUpkeep,
) -> Result<bool, PersistError> {
    let mut wrote = false;
    if reconcile_due(persist, upkeep).await? {
        let changed = persist.knowledge().reconcile_knowledge_items().await?;
        log_reconciled(changed);
        upkeep.reconciled = Some(Instant::now());
        wrote = changed > 0;
    }
    let model = model_key(service);
    if upkeep.marked_model.as_deref() != Some(model.as_str()) {
        let marked = persist
            .knowledge()
            .mark_knowledge_items_for_model(&model)
            .await?;
        upkeep.marked_model = Some(model);
        wrote |= marked > 0;
    }
    Ok(wrote)
}

async fn reconcile_due(
    persist: &PersistHandle,
    upkeep: &mut SweepUpkeep,
) -> Result<bool, PersistError> {
    if upkeep
        .reconciled
        .is_some_and(|at| at.elapsed() < RECONCILE_EVERY)
    {
        return Ok(false);
    }
    match persist.knowledge().knowledge_reconciled_age().await? {
        Some(age) if age < RECONCILE_EVERY => {
            upkeep.reconciled = Some(Instant::now().checked_sub(age).unwrap_or_else(Instant::now));
            Ok(false)
        }
        _ => Ok(true),
    }
}

fn log_reconciled(changed: i64) {
    if changed > 0 {
        tracing::info!(changed, "knowledge items reconciled with their sources");
    }
}

async fn rekey_at_start(persist: &PersistHandle, service: &EmbeddingService) {
    match rekey_url_keyed_rows(persist, service).await {
        Ok(rows) => log_rekeyed(rows),
        Err(error) => tracing::warn!(%error, "knowledge embedding rekey failed"),
    }
}

fn log_rekeyed(rows: u64) {
    if rows > 0 {
        tracing::info!(
            rows,
            "knowledge embeddings moved to the host-independent key"
        );
    }
}

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "knowledge_embedding",
    Cadence::Every(Duration::from_secs(
        crate::knowledge_settings::meta_knowledge_embedding::DEFAULT_INTERVAL_SECS,
    )),
)
.role(LEASE_ROLE);

pub async fn run(
    persist: PersistHandle,
    service: EmbeddingService,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    rekey_at_start(&persist, &service).await;
    let mut breaker = CircuitBreaker::new(3, Duration::from_secs(30), Duration::from_secs(300));
    let mut upkeep = SweepUpkeep::default();
    let mut wait = KnowledgeSweepSettings::load(&persist).await.interval;
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            _ = tokio::time::sleep(wait) => {
                wait = KnowledgeSweepSettings::load(&persist).await.interval;
                let sweep = SweepCtx { persist: &persist, service: &service, record: &record };
                sweep_logging_errors(&sweep, &mut breaker, &mut upkeep, wait).await;
            }
        }
    }
}

pub(super) struct SweepCtx<'a> {
    pub(super) persist: &'a PersistHandle,
    pub(super) service: &'a EmbeddingService,
    pub(super) record: &'a WorkerRecord,
}

pub(super) async fn sweep_logging_errors(
    ctx: &SweepCtx<'_>,
    breaker: &mut CircuitBreaker,
    upkeep: &mut SweepUpkeep,
    lease_interval: Duration,
) {
    let ran = Ran::scheduled(false, DueReason::Scheduled);
    match lead_sweep(ctx.persist, ctx.service, breaker, upkeep, lease_interval).await {
        Ok(Sweep::Led) => ctx.record.ran(ran).await,
        Ok(Sweep::StoodDown(refusal)) => ctx.record.refused(refusal),
        Err(error) => {
            tracing::warn!(%error, "knowledge embedding sweep failed");
            ctx.record.failed(&error.to_string(), ran).await;
        }
    }
}

fn classify_embedding_error(error: crate::analysis::EmbedError) -> String {
    use crate::analysis::EmbedError;
    let permanent = match &error {
        EmbedError::Http(message) => ["HTTP 401", "HTTP 403", "HTTP 404"]
            .iter()
            .any(|status| message.starts_with(status)),
        EmbedError::Rejected { .. } | EmbedError::Refused(_) => true,
        _ => false,
    };
    let category = if permanent { "permanent" } else { "transient" };
    format!("[{category}] {error}")
}

#[cfg(test)]
pub mod retry_tests {
    use super::classify_embedding_error;
    use crate::analysis::EmbedError;

    #[test]
    fn transport_outages_remain_retryable_and_invalid_requests_are_terminal() {
        assert!(
            classify_embedding_error(EmbedError::Http("HTTP 503: unavailable".into()))
                .starts_with("[transient]")
        );
        assert!(classify_embedding_error(EmbedError::Disabled).starts_with("[transient]"));
        for status in [400, 413, 422] {
            let status = reqwest::StatusCode::from_u16(status).unwrap_or_default();
            let body = "invalid input".to_owned();
            let classified = classify_embedding_error(EmbedError::Rejected { status, body });
            assert!(
                classified.starts_with("[permanent] Infinity HTTP error: HTTP 4"),
                "{classified}"
            );
        }
        assert!(
            classify_embedding_error(EmbedError::Http("HTTP 404: no such model".into()))
                .starts_with("[permanent]")
        );
    }
}
