use std::time::Duration;

use super::rows::local_url_missing_row;
use crate::llm::openrouter::key_probe::transport_kind;
use crate::llm::provider::LocalEndpoint;
use crate::machine_state::{Capability, CapabilityRow};

pub const LOCAL_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

fn models_url(base: &str) -> String {
    let root = base.strip_suffix("/v1").unwrap_or(base);
    format!("{root}/v1/models")
}

pub async fn probe_local(
    client: &reqwest::Client,
    endpoint: &LocalEndpoint,
    key: &str,
) -> Vec<CapabilityRow> {
    let Some(base) = endpoint.base_url() else {
        return vec![local_url_missing_row()];
    };
    let mut request = client.get(models_url(base)).timeout(LOCAL_PROBE_TIMEOUT);
    if !key.is_empty() {
        request = request.bearer_auth(key);
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return vec![CapabilityRow::new(
                Capability::LocalLlmEndpoint,
                false,
                format!("unreachable: {}", transport_kind(&error)),
            )];
        }
    };
    let status = response.status().as_u16();
    let answered = CapabilityRow::new(Capability::LocalLlmEndpoint, true, None);
    match status {
        200..=299 => vec![
            answered,
            CapabilityRow::new(Capability::LocalLlmKey, true, None),
        ],
        401 | 403 => vec![
            answered,
            CapabilityRow::new(
                Capability::LocalLlmKey,
                false,
                format!(
                    "key rejected ({status}); read from {}",
                    endpoint.api_key_env.trim()
                ),
            ),
        ],
        _ => vec![CapabilityRow::new(
            Capability::LocalLlmEndpoint,
            false,
            format!("answered HTTP {status}"),
        )],
    }
}
