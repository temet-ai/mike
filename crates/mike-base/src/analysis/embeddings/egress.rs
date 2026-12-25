use std::net::IpAddr;

use super::{EmbedError, EmbeddingConfig};

pub const ALLOW_REMOTE_SETTING: &str = "semantic.allow_remote_embedding";

pub fn url_host(url: &str) -> Option<String> {
    let parsed = reqwest::Url::parse(url).ok()?;
    parsed
        .host_str()
        .map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
}

pub fn is_loopback_url(url: &str) -> bool {
    let Some(host) = url_host(url) else {
        return false;
    };
    if host == "localhost" {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

pub fn permit(config: &EmbeddingConfig) -> Result<(), EmbedError> {
    if config.allow_remote || is_loopback_url(&config.url) {
        Ok(())
    } else {
        Err(EmbedError::Refused(crate::config::load::redact_url(
            &config.url,
        )))
    }
}
