use std::sync::Arc;

use async_trait::async_trait;
use mike_wright::wright::remedies::{Halt, Rule, RuleOwner, SettingOwner};
use mike_wright::wright::state::WrightState;
use serde_json::Value;

use crate::change_log::ChangeSource;
use crate::filter::service::{FilterRulePatchInput, FilterService, FilterServiceError};
use crate::settings::service::{SettingsService, SettingsServiceError};
use crate::state::AppState;
use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

struct Settings(Arc<SettingsService>);

#[async_trait]
impl SettingOwner for Settings {
    async fn set(
        &self,
        key: &str,
        value: Value,
        source: &ChangeSource,
    ) -> Result<(Value, Vec<i64>), Halt> {
        self.0
            .set_for_machine_with_source(key, value, None, source)
            .await
            .map_err(|e| match e {
                SettingsServiceError::Persistence(e) => e.into(),
                other => Halt::Refused(other.to_string()),
            })
    }
}

struct Rules {
    persist: PersistHandle,
    filters: Arc<FilterService>,
}

#[async_trait]
impl RuleOwner for Rules {
    async fn rule(&self, id: i64) -> Result<Option<Rule>, PersistError> {
        let rules = self.persist.proxy().list_filter_rules().await?;
        Ok(rules
            .into_iter()
            .find(|rule| rule.id == id)
            .map(|rule| Rule {
                id: rule.id,
                enabled: rule.enabled,
                updated_at: rule.updated_at,
            }))
    }

    async fn set_enabled(&self, id: i64, enabled: bool) -> Result<(), Halt> {
        let patch = FilterRulePatchInput {
            enabled: Some(enabled),
            ..FilterRulePatchInput::default()
        };
        self.filters
            .update(id, patch)
            .await
            .map(|_| ())
            .map_err(|e| match e {
                FilterServiceError::Persistence(e) => e.into(),
                other => Halt::Refused(other.to_string()),
            })
    }
}

pub fn setting_owner(settings: Arc<SettingsService>) -> Arc<dyn SettingOwner> {
    Arc::new(Settings(settings))
}

pub fn rule_owner(persist: PersistHandle, filters: Arc<FilterService>) -> Arc<dyn RuleOwner> {
    Arc::new(Rules { persist, filters })
}

pub fn wright_state(state: &AppState) -> WrightState {
    WrightState {
        base: state.base.clone(),
        settings: state.settings_service().cloned().map(setting_owner),
        rules: state
            .persist()
            .cloned()
            .zip(state.filter_service().cloned())
            .map(|(persist, filters)| rule_owner(persist, filters)),
    }
}
