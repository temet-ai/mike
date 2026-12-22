use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::change_log::ChangeSource;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::wright::state::WrightState;

#[async_trait]
pub trait SettingOwner: Send + Sync {
    async fn set(
        &self,
        key: &str,
        value: Value,
        source: &ChangeSource,
    ) -> Result<(Value, Vec<i64>), Halt>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub id: i64,
    pub enabled: bool,
    pub updated_at: DateTime<Utc>,
}

#[async_trait]
pub trait RuleOwner: Send + Sync {
    async fn rule(&self, id: i64) -> Result<Option<Rule>, PersistError>;

    async fn set_enabled(&self, id: i64, enabled: bool) -> Result<(), Halt>;
}

#[derive(Clone)]
pub struct Owners {
    pub persist: PersistHandle,
    pub settings: Option<Arc<dyn SettingOwner>>,
    pub rules: Option<Arc<dyn RuleOwner>>,
}

impl Owners {
    pub(crate) fn from_state(state: &WrightState) -> Option<Self> {
        Some(Self {
            persist: state.persist()?.clone(),
            settings: state.settings.clone(),
            rules: state.rules.clone(),
        })
    }

    pub(crate) fn settings(&self) -> Result<&dyn SettingOwner, Halt> {
        self.settings.as_deref().ok_or_else(|| {
            Halt::Transient("the settings service is not running in this process".to_owned())
        })
    }

    pub(crate) fn rules(&self) -> Result<&dyn RuleOwner, Halt> {
        self.rules.as_deref().ok_or_else(|| {
            Halt::Transient("the filter rule service is not running in this process".to_owned())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Halt {
    Refused(String),
    Failed(String),
    Transient(String),
    TakenOver,
}

impl From<PersistError> for Halt {
    fn from(e: PersistError) -> Self {
        Halt::Transient(e.to_string())
    }
}
