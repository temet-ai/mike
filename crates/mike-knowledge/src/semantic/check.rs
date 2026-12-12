use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::analysis::embeddings::{
    EmbeddingConfig, EmbeddingService, RecordStatus, VerifiedRecord,
};
use crate::embed_worker::knowledge_key::keys_for;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::semantic::{EmbedderRow, NewEmbedder, parse_vector};

use super::embedder::{
    CANARY_VERSION, CanaryVectors, EmbedderShape, PREFIX_VERSION, VERIFY_SAMPLE, canary_texts,
    cosine, embedder_key, same_embedder, verify_passes,
};
use super::{SemanticError, egress, embed_error};

pub const MODEL_SETTING: &str = "embedding.model";
pub const CHUNK_SETTING: &str = "embedding.chunk_max_chars";

pub async fn embed_checked(
    embedding: &EmbeddingService,
    texts: &[String],
    allow_remote: bool,
) -> Result<(EmbeddingConfig, Vec<Vec<f32>>), SemanticError> {
    embedding
        .embed_documents_checked(texts, |c| egress::allow(c, allow_remote))
        .await
        .map_err(embed_error)
}

fn stored_canaries(row: &EmbedderRow) -> Option<CanaryVectors> {
    serde_json::from_value(row.canary_vectors.clone()).ok()
}

fn seen_shape<'a>(config: &'a EmbeddingConfig, seen: &'a CanaryVectors) -> EmbedderShape<'a> {
    EmbedderShape {
        model: &config.model,
        dim: seen.vectors.first().map_or(0, Vec::len),
        chunk_max_chars: config.chunk_max_chars,
        prefix_version: PREFIX_VERSION,
        canaries: seen,
    }
}

fn stored_shape<'a>(row: &'a EmbedderRow, stored: &'a CanaryVectors) -> EmbedderShape<'a> {
    EmbedderShape {
        model: &row.model,
        dim: usize::try_from(row.dim).unwrap_or(0),
        chunk_max_chars: usize::try_from(row.chunk_max_chars).unwrap_or(0),
        prefix_version: &row.prefix_version,
        canaries: stored,
    }
}

fn shape_matches(row: &EmbedderRow, config: &EmbeddingConfig, seen: &CanaryVectors) -> bool {
    stored_canaries(row)
        .is_some_and(|stored| same_embedder(&stored_shape(row, &stored), &seen_shape(config, seen)))
}

fn canaries_agree(row: &EmbedderRow, seen: &CanaryVectors) -> bool {
    stored_canaries(row).is_some_and(|stored| {
        stored.version == seen.version
            && stored.vectors.len() == seen.vectors.len()
            && stored
                .vectors
                .iter()
                .zip(&seen.vectors)
                .all(|(a, b)| cosine(a, b) >= super::embedder::SAME_EMBEDDER_MIN_COSINE)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum OffRecordReason {
    SameModelOtherVectors { record_model: String },
    NotStoredSetting { record_model: String, model: String },
}

impl std::fmt::Display for OffRecordReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SameModelOtherVectors { record_model } => write!(
                f,
                "this machine's embedding server returns other vectors for the model of record \
                 {record_model}; run `mike semantic embedder adopt` if its vectors are the ones to keep"
            ),
            Self::NotStoredSetting {
                record_model,
                model,
            } => write!(
                f,
                "this machine embeds with {model}, but the model of record is {record_model} and the \
                 stored embedding.model setting does not name {model}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecordCheck {
    Verified(EmbedderRow),
    Adopted(EmbedderRow),
    OffRecord {
        record: EmbedderRow,
        reason: OffRecordReason,
    },
}

impl RecordCheck {
    pub fn record(&self) -> &EmbedderRow {
        match self {
            Self::Verified(row) | Self::Adopted(row) | Self::OffRecord { record: row, .. } => row,
        }
    }
}

pub fn verified_record(row: &EmbedderRow, config: &EmbeddingConfig) -> VerifiedRecord {
    VerifiedRecord {
        record_id: row.id,
        model: row.model.clone(),
        url: config.url.clone(),
        chunk_max_chars: usize::try_from(row.chunk_max_chars).unwrap_or(0),
        dim: usize::try_from(row.dim).unwrap_or(0),
    }
}

pub async fn check_record(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
) -> Result<(EmbeddingConfig, RecordCheck), SemanticError> {
    let (config, vectors) = embedding
        .embed_canaries(&canary_texts())
        .await
        .map_err(embed_error)?;
    let seen = CanaryVectors::new(vectors);
    let Some(current) = persist.knowledge().current_semantic_embedder().await? else {
        let row = adopt_seen(persist, &config, &seen, Adoption::Observed(None)).await?;
        return Ok((config, RecordCheck::Adopted(row)));
    };
    if shape_matches(&current, &config, &seen) {
        persist
            .knowledge()
            .touch_semantic_embedder(current.id, &config.url)
            .await?;
        record_knowledge_keys(persist, &current).await?;
        return Ok((config, RecordCheck::Verified(current)));
    }
    if current.model == config.model && !canaries_agree(&current, &seen) {
        let reason = OffRecordReason::SameModelOtherVectors {
            record_model: current.model.clone(),
        };
        return Ok((config, off_record(current, reason)));
    }
    if stored_settings_name(persist, &current, &config).await? {
        let row = adopt_seen(
            persist,
            &config,
            &seen,
            Adoption::Observed(Some(current.id)),
        )
        .await?;
        return Ok((config, RecordCheck::Adopted(row)));
    }
    let reason = OffRecordReason::NotStoredSetting {
        record_model: current.model.clone(),
        model: config.model.clone(),
    };
    Ok((config, off_record(current, reason)))
}

fn off_record(record: EmbedderRow, reason: OffRecordReason) -> RecordCheck {
    RecordCheck::OffRecord { record, reason }
}

async fn stored_settings_name(
    persist: &PersistHandle,
    current: &EmbedderRow,
    config: &EmbeddingConfig,
) -> Result<bool, SemanticError> {
    if current.model != config.model {
        let stored = persist.setting_value(MODEL_SETTING).await?;
        if stored.as_ref().and_then(|v| v.as_str()) != Some(config.model.as_str()) {
            return Ok(false);
        }
    }
    if usize::try_from(current.chunk_max_chars).ok() != Some(config.chunk_max_chars) {
        let stored = persist.setting_value(CHUNK_SETTING).await?;
        let wanted = u64::try_from(config.chunk_max_chars).ok();
        if stored.as_ref().and_then(serde_json::Value::as_u64) != wanted {
            return Ok(false);
        }
    }
    Ok(true)
}

pub async fn adopt_record(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
) -> Result<(EmbeddingConfig, EmbedderRow), SemanticError> {
    let (config, vectors) = embedding
        .embed_canaries(&canary_texts())
        .await
        .map_err(embed_error)?;
    let row = adopt_seen(
        persist,
        &config,
        &CanaryVectors::new(vectors),
        Adoption::Explicit,
    )
    .await?;
    Ok((config, row))
}

pub(super) enum Adoption {
    Observed(Option<i64>),
    Explicit,
}

async fn adopt_seen(
    persist: &PersistHandle,
    config: &EmbeddingConfig,
    seen: &CanaryVectors,
    adoption: Adoption,
) -> Result<EmbedderRow, SemanticError> {
    let inserted_id = insert_seen(persist, config, seen, Utc::now(), adoption).await?;
    read_adopted(persist, inserted_id).await
}

pub(super) async fn insert_seen(
    persist: &PersistHandle,
    config: &EmbeddingConfig,
    seen: &CanaryVectors,
    now: DateTime<Utc>,
    adoption: Adoption,
) -> Result<i64, SemanticError> {
    let dim = seen.vectors.first().map_or(0, Vec::len);
    let key = embedder_key(&config.model, dim, config.chunk_max_chars, now);
    let new_record = NewEmbedder {
        embedder_key: &key,
        model: &config.model,
        dim: i32::try_from(dim).unwrap_or(0),
        chunk_max_chars: i32::try_from(config.chunk_max_chars).unwrap_or(0),
        prefix_version: PREFIX_VERSION,
        url: &config.url,
        canary_version: CANARY_VERSION,
        canary_vectors: serde_json::to_value(seen)
            .map_err(crate::store::persistence::PersistError::from)?,
        first_seen_at: now,
    };
    match adoption {
        Adoption::Explicit => Ok(persist
            .knowledge()
            .insert_semantic_embedder(&new_record)
            .await?),
        Adoption::Observed(expected) => persist
            .knowledge()
            .replace_semantic_embedder(&new_record, expected)
            .await?
            .ok_or_else(|| {
                SemanticError::OffRecord(
                    "the model of record changed during adoption; its canaries must be checked"
                        .to_owned(),
                )
            }),
    }
}

pub(super) async fn read_adopted(
    persist: &PersistHandle,
    inserted_id: i64,
) -> Result<EmbedderRow, SemanticError> {
    let row = persist
        .knowledge()
        .read_current_semantic_embedder()
        .await?
        .ok_or(SemanticError::NoEmbedder)?;
    if row.id != inserted_id {
        return Err(SemanticError::OffRecord(format!(
            "adopted record {inserted_id} was replaced by record {}; its canaries must be checked",
            row.id
        )));
    }
    record_knowledge_keys(persist, &row).await?;
    Ok(row)
}

async fn record_knowledge_keys(
    persist: &PersistHandle,
    row: &EmbedderRow,
) -> Result<(), SemanticError> {
    let keys = keys_for(
        &row.model,
        usize::try_from(row.chunk_max_chars).unwrap_or(0),
    );
    persist
        .knowledge()
        .set_record_knowledge_keys(row.id, &keys.accepted())
        .await?;
    Ok(())
}

pub async fn ensure_embedder(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
    allow_remote: bool,
) -> Result<EmbedderRow, SemanticError> {
    if !egress::allow(&embedding.current_config(), allow_remote) {
        return Err(SemanticError::EgressBlocked);
    }
    match check_record(persist, embedding).await? {
        (_, RecordCheck::Verified(row) | RecordCheck::Adopted(row)) => Ok(row),
        (_, RecordCheck::OffRecord { reason, .. }) => {
            Err(SemanticError::OffRecord(reason.to_string()))
        }
    }
}

pub async fn gated_record(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
) -> Result<Option<EmbedderRow>, SemanticError> {
    let verified = match embedding.record_status() {
        RecordStatus::Unattached => return Ok(None),
        RecordStatus::Verified(verified) => verified,
        other => {
            let reason = other.blocked_reason().unwrap_or_default();
            return Err(SemanticError::OffRecord(reason));
        }
    };
    match persist.knowledge().current_semantic_embedder().await? {
        Some(row) if row.id == verified.record_id => Ok(Some(row)),
        _ => Err(SemanticError::OffRecord(
            "the model of record changed and this machine has not checked it yet".to_owned(),
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VerifyReport {
    pub embedder_key: String,
    pub since: DateTime<Utc>,
    pub sample_ids: Vec<i64>,
    pub cosines: Vec<f64>,
    pub min_cosine: Option<f64>,
    pub passed: bool,
    pub written: bool,
}

pub async fn verify_copy_window(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
    since: DateTime<Utc>,
    execute: bool,
    allow_remote: bool,
) -> Result<VerifyReport, SemanticError> {
    let current = persist
        .knowledge()
        .current_semantic_embedder()
        .await?
        .ok_or(SemanticError::NoEmbedder)?;
    let sample = persist
        .knowledge()
        .semantic_verify_sample(since, &current.model, "verify-v1", VERIFY_SAMPLE)
        .await?;
    let texts: Vec<String> = sample.iter().map(|s| s.chunk_text.clone()).collect();
    let (_, vectors) = embed_checked(embedding, &texts, allow_remote).await?;
    let cosines: Vec<f64> = sample
        .iter()
        .zip(&vectors)
        .map(|(s, v)| cosine(&parse_vector(&s.embedding), v))
        .collect();
    let min_cosine = cosines.iter().copied().reduce(f64::min);
    let passed = verify_passes(&cosines);
    let sample_ids: Vec<i64> = sample.iter().map(|s| s.id).collect();
    let written = if passed && execute {
        let verify = serde_json::json!({ "sample_ids": sample_ids, "min_cosine": min_cosine });
        persist
            .knowledge()
            .set_semantic_copy_window(current.id, since, &verify)
            .await?
    } else {
        false
    };
    Ok(VerifyReport {
        embedder_key: current.embedder_key,
        since,
        sample_ids,
        cosines,
        min_cosine,
        passed,
        written,
    })
}
