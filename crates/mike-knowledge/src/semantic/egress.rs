use serde::Serialize;

use crate::analysis::embeddings::EmbeddingConfig;
use crate::analysis::rerank::RerankConfig;

pub use crate::analysis::embeddings::egress::{is_loopback_url, url_host};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressState {
    Loopback,
    RemoteBlocked,
    RemoteAllowed,
}

pub fn egress_state_for_url(url: &str, allow_remote: bool) -> EgressState {
    if is_loopback_url(url) {
        EgressState::Loopback
    } else if allow_remote {
        EgressState::RemoteAllowed
    } else {
        EgressState::RemoteBlocked
    }
}

pub fn egress_state(config: &EmbeddingConfig, allow_remote: bool) -> EgressState {
    egress_state_for_url(&config.url, allow_remote)
}

pub fn allow_rerank(config: &RerankConfig, allow_remote: bool) -> bool {
    egress_state_for_url(&config.url, allow_remote) != EgressState::RemoteBlocked
}

pub fn allow(config: &EmbeddingConfig, allow_remote: bool) -> bool {
    egress_state(config, allow_remote) != EgressState::RemoteBlocked
}
