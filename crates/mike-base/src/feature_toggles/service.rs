use std::sync::Arc;

use tokio::sync::Mutex;

use crate::change_log::{ChangeSource, current_build};
use crate::config::FeatureToggleWriteGuard;
use crate::mike_state::{InForce, ReloadCause};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, thiserror::Error)]
pub enum FeatureToggleServiceError {
    #[error("unknown feature toggle key: {0}")]
    NotFound(String),

    #[error("persistence error: {0}")]
    Persistence(#[from] PersistError),
}

pub struct FeatureToggleService {
    in_force: InForce,

    write_lock: Arc<Mutex<FeatureToggleWriteGuard>>,

    persist: PersistHandle,
}

impl FeatureToggleService {
    pub async fn reconcile_on_startup(
        in_force: InForce,
        write_lock: Arc<Mutex<FeatureToggleWriteGuard>>,
        persist: PersistHandle,
    ) -> anyhow::Result<Arc<Self>> {
        let service = Arc::new(Self {
            in_force,
            write_lock,
            persist,
        });
        if service.in_force.version().is_none() {
            service.reload_from_db().await?;
        }
        Ok(service)
    }

    pub async fn reload_from_db(&self) -> Result<(), PersistError> {
        self.in_force
            .reload(&self.persist, ReloadCause::Reload)
            .await
            .map(|_| ())
    }

    pub async fn set(
        &self,
        key: &str,
        enabled: bool,
    ) -> Result<(&'static str, bool), FeatureToggleServiceError> {
        let (canonical, enabled, _ids) = self
            .set_with_source(key, enabled, &ChangeSource::internal())
            .await?;
        Ok((canonical, enabled))
    }

    pub async fn set_with_source(
        &self,
        key: &str,
        enabled: bool,
        source: &ChangeSource,
    ) -> Result<(&'static str, bool, Vec<i64>), FeatureToggleServiceError> {
        let meta = super::TOGGLE_META
            .iter()
            .find(|m| m.key == key)
            .ok_or_else(|| FeatureToggleServiceError::NotFound(key.to_owned()))?;

        let applies = serde_json::to_value(meta.applies).unwrap_or(serde_json::Value::Null);
        let source_json = source
            .clone()
            .with_detail("applies", applies)
            .to_setting_json(&current_build());

        let _guard = self.write_lock.lock().await;

        let ids = self
            .persist
            .upsert_feature_toggle_with_source(key, enabled, &source_json)
            .await?;

        if let Err(error) = self
            .in_force
            .reload(&self.persist, ReloadCause::Toggle)
            .await
        {
            tracing::warn!(%error, key, "feature toggle saved; the settings in force reload on the next change notice");
        }

        Ok((meta.key, enabled, ids))
    }
}
