use std::time::Duration;

use crate::machine_state::{Capability, CapabilityRow};

pub const KEY_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const KEY_LIMIT_MARKER: &str = "key limit exceeded";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyProbe {
    Valid,
    Missing,
    LimitExceeded { status: u16 },
    Rejected { status: u16 },
    Unreachable { kind: &'static str },
}

impl KeyProbe {
    pub fn into_result(self) -> Result<(), String> {
        match self {
            Self::Valid => Ok(()),
            Self::Missing => Err("no OpenRouter key configured".to_owned()),
            Self::LimitExceeded { status } => {
                Err(format!("OpenRouter key limit exceeded (HTTP {status})"))
            }
            Self::Rejected { status } => {
                Err(format!("OpenRouter rejected the key (HTTP {status})"))
            }
            Self::Unreachable { kind } => Err(format!("request to OpenRouter failed: {kind}")),
        }
    }

    pub fn capability_row(&self) -> CapabilityRow {
        let (ok, detail) = match self {
            Self::Valid => (true, None),
            Self::Missing => (false, Some("no key configured".to_owned())),
            Self::LimitExceeded { status } => {
                (false, Some(format!("key limit exceeded ({status})")))
            }
            Self::Rejected { status: 401 } => (false, Some("key rejected (401)".to_owned())),
            Self::Rejected { status } => (false, Some(format!("key rejected ({status})"))),
            Self::Unreachable { kind } => (false, Some(format!("openrouter unreachable: {kind}"))),
        };
        CapabilityRow::new(Capability::OpenRouterKey, ok, detail)
    }
}

pub fn transport_kind(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else if error.is_connect() {
        "connect"
    } else if error.is_body() || error.is_decode() {
        "body"
    } else {
        "request"
    }
}

pub async fn probe_openrouter_key(client: &reqwest::Client, base_url: &str, key: &str) -> KeyProbe {
    if key.trim().is_empty() {
        return KeyProbe::Missing;
    }
    let url = format!("{base_url}/key");
    let response = match client
        .get(&url)
        .bearer_auth(key)
        .timeout(KEY_PROBE_TIMEOUT)
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            return KeyProbe::Unreachable {
                kind: transport_kind(&error),
            };
        }
    };
    let status = response.status().as_u16();
    if response.status().is_success() {
        return KeyProbe::Valid;
    }
    let body = response.text().await.unwrap_or_default();
    if status == 403 && body.to_ascii_lowercase().contains(KEY_LIMIT_MARKER) {
        return KeyProbe::LimitExceeded { status };
    }
    KeyProbe::Rejected { status }
}
