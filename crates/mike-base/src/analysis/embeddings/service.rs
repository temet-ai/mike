use std::sync::Arc;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};

use super::egress::{ALLOW_REMOTE_SETTING, permit};
use super::record_gate::{GateState, RecordStatus, VerifiedRecord};
use super::{
    CONNECT_TIMEOUT, DEFAULT_DIM, EmbedError, EmbeddingConfig, HTTP_TIMEOUT, KEPT_OPEN,
    prefixes_for,
};
use crate::config::load::redact_url;

#[derive(Serialize)]
struct EmbedRequest<'a> {
    model: &'a str,
    input: &'a [String],
}

#[derive(Deserialize)]
struct EmbedResponse {
    data: Vec<EmbedData>,
}

#[derive(Deserialize)]
struct EmbedData {
    embedding: Vec<f32>,
}

#[derive(Clone)]
pub struct EmbeddingService {
    inner: Arc<Inner>,
}

struct Inner {
    config: RwLock<EmbeddingConfig>,
    gate: RwLock<GateState>,
    client: reqwest::Client,
    attributed_rss_bytes: AtomicU64,
}

impl std::fmt::Debug for EmbeddingService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let config = self.snapshot_config();
        f.debug_struct("EmbeddingService")
            .field("enabled", &config.enabled)
            .field("url", &redact_url(&config.url))
            .field("model", &config.model)
            .finish()
    }
}

fn transport_failure(url: &str, error: reqwest::Error) -> EmbedError {
    let unreachable = error.is_connect();
    let reason = format!("{}: {}", redact_url(url), error.without_url());
    if unreachable {
        EmbedError::Unreachable(reason)
    } else {
        EmbedError::Http(reason)
    }
}

fn refusal_of(status: StatusCode, body: String) -> EmbedError {
    match status {
        StatusCode::BAD_REQUEST
        | StatusCode::PAYLOAD_TOO_LARGE
        | StatusCode::UNPROCESSABLE_ENTITY => EmbedError::Rejected { status, body },
        _ => EmbedError::Http(format!("HTTP {status}: {body}")),
    }
}

impl EmbeddingService {
    pub fn new(config: &EmbeddingConfig) -> Self {
        let client = crate::http_client::builder("embeddings")
            .connect_timeout(CONNECT_TIMEOUT)
            .pool_idle_timeout(None)
            .tcp_keepalive(KEPT_OPEN)
            .build()
            .unwrap_or_else(|_| crate::http_client::client("embeddings"));

        Self {
            inner: Arc::new(Inner {
                config: RwLock::new(config.clone()),
                gate: RwLock::new(GateState::Unattached),
                client,
                attributed_rss_bytes: AtomicU64::new(0),
            }),
        }
    }

    fn snapshot_config(&self) -> EmbeddingConfig {
        self.inner
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn gate_state(&self) -> GateState {
        self.inner
            .gate
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_gate(&self, next: GateState) {
        *self.inner.gate.write().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub fn attach_record_gate(&self) {
        let mut gate = self.inner.gate.write().unwrap_or_else(|e| e.into_inner());
        if *gate == GateState::Unattached {
            *gate = GateState::Unchecked;
        }
    }

    pub fn record_verified(&self, record: VerifiedRecord) {
        self.set_gate(GateState::Verified(record));
    }

    pub fn record_refused(&self, reason: String) {
        self.set_gate(GateState::OffRecord(reason));
    }

    pub fn record_status(&self) -> RecordStatus {
        self.gate_state().status(&self.snapshot_config())
    }

    fn open_for(&self, config: &EmbeddingConfig) -> Result<(), EmbedError> {
        if !config.enabled {
            return Err(EmbedError::Disabled);
        }
        match self.gate_state().status(config).blocked_reason() {
            Some(reason) => Err(EmbedError::OffRecord(reason)),
            None => Ok(()),
        }
    }

    pub fn apply_setting(&self, key: &str, value: &serde_json::Value) -> bool {
        let mut config = self.inner.config.write().unwrap_or_else(|e| e.into_inner());
        Self::assign_setting(&mut config, key, value)
    }

    pub fn apply_stored_setting(&self, key: &str, value: &serde_json::Value) -> bool {
        let mut config = self.inner.config.write().unwrap_or_else(|e| e.into_inner());
        let before = config.clone();
        Self::assign_setting(&mut config, key, value) && *config != before
    }

    fn assign_setting(config: &mut EmbeddingConfig, key: &str, value: &serde_json::Value) -> bool {
        match key {
            "embedding.enabled" => {
                if let Some(v) = value.as_bool() {
                    config.enabled = v;
                    true
                } else {
                    false
                }
            }
            "embedding.url" => {
                if let Some(v) = value.as_str() {
                    config.url = v.trim_end_matches('/').to_string();
                    true
                } else {
                    false
                }
            }
            "embedding.model" => {
                if let Some(v) = value.as_str() {
                    config.model = v.to_owned();
                    true
                } else {
                    false
                }
            }
            "embedding.chunk_max_chars" => {
                if let Some(v) = value.as_u64() {
                    config.chunk_max_chars = v.max(1) as usize;
                    true
                } else {
                    false
                }
            }
            ALLOW_REMOTE_SETTING => {
                if let Some(v) = value.as_bool() {
                    config.allow_remote = v;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub fn current_config(&self) -> EmbeddingConfig {
        self.snapshot_config()
    }

    pub fn is_enabled(&self) -> bool {
        self.snapshot_config().enabled
    }

    pub fn is_available(&self) -> bool {
        self.unavailable_reason().is_none()
    }

    pub fn unavailable_reason(&self) -> Option<String> {
        self.open_for(&self.snapshot_config())
            .err()
            .map(|error| error.to_string())
    }

    pub fn model_name(&self) -> String {
        self.snapshot_config().model
    }

    pub fn url(&self) -> String {
        self.snapshot_config().url
    }

    pub fn dim(&self) -> usize {
        match self.record_status() {
            RecordStatus::Verified(record) => record.dim,
            _ => DEFAULT_DIM,
        }
    }

    pub fn chunk_max_chars(&self) -> usize {
        self.snapshot_config().chunk_max_chars
    }

    pub fn attributed_rss_bytes(&self) -> u64 {
        self.inner.attributed_rss_bytes.load(Ordering::Acquire)
    }

    pub async fn warm(&self) -> Result<(), EmbedError> {
        Ok(())
    }

    pub async fn embed_query(&self, query: &str) -> Result<Vec<f32>, EmbedError> {
        let prefix = prefixes_for(&self.snapshot_config().model).query;
        let mut out = self.embed_batch(vec![format!("{prefix}{query}")]).await?;
        out.pop()
            .ok_or_else(|| EmbedError::Parse("empty response for single query".to_string()))
    }

    pub async fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbedError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefix = prefixes_for(&self.snapshot_config().model).document;
        let prefixed: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        self.embed_batch(prefixed).await
    }

    pub async fn embed_titled_chunks(
        &self,
        header: &str,
        chunks: &[String],
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        if chunks.is_empty() {
            return Ok(Vec::new());
        }
        let prefixes = prefixes_for(&self.snapshot_config().model);
        let texts = chunks
            .iter()
            .map(|chunk| prefixes.titled_document(header, chunk))
            .collect();
        self.embed_batch(texts).await
    }

    pub async fn embed_documents_checked(
        &self,
        texts: &[String],
        allow: impl Fn(&EmbeddingConfig) -> bool,
    ) -> Result<(EmbeddingConfig, Vec<Vec<f32>>), EmbedError> {
        let config = self.snapshot_config();
        self.open_for(&config)?;
        self.embed_prefixed(config, texts, allow).await
    }

    pub async fn embed_canaries(
        &self,
        texts: &[String],
    ) -> Result<(EmbeddingConfig, Vec<Vec<f32>>), EmbedError> {
        let config = self.snapshot_config();
        if !config.enabled {
            return Err(EmbedError::Disabled);
        }
        self.embed_prefixed(config, texts, |_| true).await
    }

    async fn embed_prefixed(
        &self,
        config: EmbeddingConfig,
        texts: &[String],
        allow: impl Fn(&EmbeddingConfig) -> bool,
    ) -> Result<(EmbeddingConfig, Vec<Vec<f32>>), EmbedError> {
        if !allow(&config) {
            return Err(EmbedError::Refused(redact_url(&config.url)));
        }
        if texts.is_empty() {
            return Ok((config, Vec::new()));
        }
        let prefix = prefixes_for(&config.model).document;
        let prefixed: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        let vectors = self.post_to_infinity(&config, &prefixed).await?;
        Ok((config, vectors))
    }

    pub async fn embed(&self, text: &str) -> Result<Vec<f32>, EmbedError> {
        let mut out = self.embed_batch(vec![text.to_string()]).await?;
        out.pop()
            .ok_or_else(|| EmbedError::Parse("empty response for single embed".to_string()))
    }

    pub async fn embed_batch(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>, EmbedError> {
        let config = self.snapshot_config();
        self.open_for(&config)?;
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        self.post_to_infinity(&config, &texts).await
    }

    async fn post_to_infinity(
        &self,
        config: &EmbeddingConfig,
        texts: &[String],
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        permit(config)?;
        let url = format!("{}/embeddings", config.url.trim_end_matches('/'));
        let body = EmbedRequest {
            model: &config.model,
            input: texts,
        };

        let resp = self
            .inner
            .client
            .post(&url)
            .timeout(HTTP_TIMEOUT)
            .json(&body)
            .send()
            .await
            .map_err(|e| transport_failure(&url, e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(refusal_of(status, body));
        }

        let parsed: EmbedResponse = resp
            .json()
            .await
            .map_err(|e| EmbedError::Parse(e.without_url().to_string()))?;

        let expected = texts.len();
        if parsed.data.len() != expected {
            return Err(EmbedError::LengthMismatch {
                got: parsed.data.len(),
                expected,
            });
        }

        Ok(parsed.data.into_iter().map(|d| d.embedding).collect())
    }
}
