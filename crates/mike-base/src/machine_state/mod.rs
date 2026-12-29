use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::llm::model_ref::{ModelRef, Provider};

pub mod heartbeat;
pub mod join;
pub mod named;
pub mod nudge;
mod setting_name;
mod store;

pub use heartbeat::{first_beat, spawn_heartbeat};
pub use join::join;
pub use nudge::{Nudges, nudge, nudge_after_failure};

#[cfg(test)]
mod machine_state_heartbeat_only;
#[cfg(test)]
mod machine_state_join;
#[cfg(test)]
mod machine_state_migrations;
#[cfg(test)]
mod tests;

pub const HEARTBEAT_SECS: u64 = 60;
pub const UP_LIMIT_SECS: u64 = 180;
pub const FENCE_AFTER_SECS: u64 = 120;
pub const PROBE_PERIOD_SECS: u64 = 600;
pub const NUDGE_FLOOR_SECS: u64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    Provider(Provider),
    ClaudeCli,
    ClaudeAccount,
    CodexCli,
    AgyCli,
    OpenRouterKey,
    LocalLlmKey,
    LocalLlmEndpoint,
    EmbedderEndpoint,
    RerankerEndpoint,
    Setting(&'static str),
}

impl Capability {
    pub const PROBED: [Capability; 9] = [
        Self::ClaudeCli,
        Self::ClaudeAccount,
        Self::CodexCli,
        Self::AgyCli,
        Self::OpenRouterKey,
        Self::LocalLlmKey,
        Self::LocalLlmEndpoint,
        Self::EmbedderEndpoint,
        Self::RerankerEndpoint,
    ];

    pub fn setting(key: &str) -> Self {
        Self::Setting(setting_name::stored_name(key))
    }

    pub fn setting_key(self) -> Option<&'static str> {
        match self {
            Self::Setting(name) => name.strip_prefix(setting_name::PREFIX),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Setting(name) => name,
            Self::Provider(Provider::OpenRouter) => "provider:openrouter",
            Self::Provider(Provider::Claude) => "provider:claude",
            Self::Provider(Provider::Codex) => "provider:codex",
            Self::Provider(Provider::Local) => "provider:local",
            Self::Provider(Provider::Agy) => "provider:agy",
            Self::ClaudeCli => "cli:claude",
            Self::ClaudeAccount => "account:claude",
            Self::CodexCli => "cli:codex",
            Self::AgyCli => "cli:agy",
            Self::OpenRouterKey => "key:openrouter",
            Self::LocalLlmKey => "key:local_llm",
            Self::LocalLlmEndpoint => "endpoint:local_llm",
            Self::EmbedderEndpoint => "endpoint:embedder",
            Self::RerankerEndpoint => "endpoint:reranker",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        if let Some(key) = text.strip_prefix(setting_name::PREFIX) {
            return Some(Self::setting(key));
        }
        Provider::ALL
            .into_iter()
            .map(Self::Provider)
            .chain(Self::PROBED)
            .find(|capability| capability.as_str() == text)
    }

    pub fn noun(self) -> String {
        match self {
            Self::Setting(name) => format!(
                "the {} setting",
                name.strip_prefix(setting_name::PREFIX).unwrap_or(name)
            ),
            Self::Provider(provider) => format!("the {} provider", provider.as_str()),
            Self::ClaudeCli => "the claude CLI".to_owned(),
            Self::ClaudeAccount => "the Claude account".to_owned(),
            Self::CodexCli => "the codex CLI".to_owned(),
            Self::AgyCli => "the agy CLI".to_owned(),
            Self::OpenRouterKey => "the OpenRouter key".to_owned(),
            Self::LocalLlmKey => "the local LLM key".to_owned(),
            Self::LocalLlmEndpoint => "the local LLM".to_owned(),
            Self::EmbedderEndpoint => "the embedder".to_owned(),
            Self::RerankerEndpoint => "the reranker".to_owned(),
        }
    }

    pub fn for_provider(provider: Provider) -> &'static [Capability] {
        match provider {
            Provider::OpenRouter => &[Self::OpenRouterKey],
            Provider::Claude => &[Self::ClaudeCli],
            Provider::Codex => &[Self::CodexCli],
            Provider::Agy => &[Self::AgyCli],
            Provider::Local => &[Self::LocalLlmEndpoint, Self::LocalLlmKey],
        }
    }
}

impl Serialize for Capability {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CapabilityRow {
    pub capability: Capability,
    pub ok: bool,
    pub detail: Option<String>,
}

impl CapabilityRow {
    pub fn new(capability: Capability, ok: bool, detail: impl Into<Option<String>>) -> Self {
        Self {
            capability,
            ok,
            detail: detail.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CapabilityState {
    pub ok: bool,
    pub detail: Option<String>,
    pub checked_at: DateTime<Utc>,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Verdict {
    Yes,
    Unknown,
    No(String),
}

impl Verdict {
    pub fn is_no(&self) -> bool {
        matches!(self, Self::No(_))
    }

    fn and(self, other: Verdict) -> Verdict {
        match (self, other) {
            (Self::No(reason), _) | (_, Self::No(reason)) => Self::No(reason),
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            _ => Self::Yes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub reason: String,
    pub since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Capabilities {
    pub rows: HashMap<String, CapabilityState>,
}

impl Capabilities {
    pub fn from_rows(rows: impl IntoIterator<Item = (String, CapabilityState)>) -> Self {
        Self {
            rows: rows.into_iter().collect(),
        }
    }

    pub fn known(&self) -> bool {
        self.rows.keys().any(|key| key.starts_with("provider:"))
    }

    pub fn get(&self, capability: Capability) -> Option<&CapabilityState> {
        self.rows.get(capability.as_str())
    }

    pub fn knows(&self, provider: Provider) -> bool {
        self.get(Capability::Provider(provider))
            .is_some_and(|state| state.ok)
    }

    pub fn has(&self, capability: Capability) -> Verdict {
        match self.get(capability) {
            None => Verdict::Unknown,
            Some(state) if state.ok => Verdict::Yes,
            Some(state) => Verdict::No(match state.detail.as_deref() {
                Some(detail) if !detail.trim().is_empty() => {
                    format!("{}: {}", capability.noun(), detail.trim())
                }
                _ => format!("{} is not working", capability.noun()),
            }),
        }
    }

    fn refused_account(&self, provider: Provider) -> Option<&CapabilityState> {
        self.get(Capability::ClaudeAccount)
            .filter(|state| provider == Provider::Claude && !state.ok)
    }

    fn account_accepted(&self, provider: Provider) -> Verdict {
        self.refused_account(provider)
            .map_or(Verdict::Yes, |_| self.has(Capability::ClaudeAccount))
    }

    pub fn claude_cli(&self) -> Verdict {
        self.has(Capability::ClaudeCli)
            .and(self.account_accepted(Provider::Claude))
    }

    pub fn can_run(&self, model: &ModelRef) -> Verdict {
        if !self.known() {
            return Verdict::Unknown;
        }
        if !self.knows(model.provider) {
            return Verdict::No(format!(
                "this build does not know the {} provider",
                model.provider.as_str()
            ));
        }
        Capability::for_provider(model.provider)
            .iter()
            .fold(Verdict::Yes, |verdict, capability| {
                verdict.and(self.has(*capability))
            })
            .and(self.account_accepted(model.provider))
    }

    pub fn left_out(&self, model: &ModelRef) -> Option<LeftOut> {
        let Verdict::No(reason) = self.can_run(model) else {
            return None;
        };
        let provider = Capability::Provider(model.provider);
        let failing = if self.knows(model.provider) {
            Capability::for_provider(model.provider)
                .iter()
                .find_map(|capability| self.get(*capability).filter(|state| !state.ok))
                .or_else(|| self.refused_account(model.provider))
        } else {
            self.get(provider)
        };
        Some(LeftOut {
            reason,
            since: failing.map(|state| state.since),
        })
    }

    pub fn unchecked(&self, model: &ModelRef) -> Vec<Capability> {
        Capability::for_provider(model.provider)
            .iter()
            .copied()
            .filter(|capability| self.get(*capability).is_none())
            .collect()
    }

    pub fn ok_since(&self, capability: Capability) -> Option<DateTime<Utc>> {
        self.get(capability)
            .filter(|state| state.ok)
            .map(|state| state.since)
    }

    pub fn deciding_since(&self, model: &ModelRef) -> Option<DateTime<Utc>> {
        Capability::for_provider(model.provider)
            .iter()
            .map(|capability| self.ok_since(*capability))
            .try_fold(DateTime::<Utc>::MIN_UTC, |latest, since| {
                since.map(|since| latest.max(since))
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct MachineNow {
    pub machine_uuid: Uuid,
    pub name: String,
    pub name_source: String,
    pub host_name: Option<String>,
    pub version: i64,
    pub boot_id: Option<i64>,
    pub build_sha: Option<String>,
    pub build_version: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub heartbeat_at: Option<DateTime<Utc>>,
    pub heartbeat_age_secs: Option<f64>,
    pub up: bool,
    pub up_basis: String,
    pub caps_known: bool,
    pub capabilities: sqlx::types::Json<Capabilities>,
    pub roles: Vec<String>,
    pub sidecar_version: Option<String>,
    pub sidecar_seen_at: Option<DateTime<Utc>>,
    pub sidecar_up: bool,
    pub build_committed_at: Option<DateTime<Utc>>,
    pub behind: bool,
    pub newest_build_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YieldingMachine {
    pub machine_uuid: Uuid,
    pub behind: bool,
    pub newest_build_sha: Option<String>,
}

impl MachineNow {
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities.0
    }
}
