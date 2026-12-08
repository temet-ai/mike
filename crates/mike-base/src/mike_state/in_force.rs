use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde_json::Value;
use tokio::sync::watch;
use uuid::Uuid;

use crate::feature_toggles::{FeatureToggles, set_toggle_enabled};
use crate::settings::{SETTINGS_META, SettingApplies, SettingsOverlay, apply_db_rows_to_overlay};
use crate::store::persistence::state::settings_in_force::InForceRows;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, Default)]
pub struct SettingsInForce {
    pub toggles: Arc<FeatureToggles>,
    pub settings: Arc<SettingsOverlay>,
    pub rows: Arc<BTreeMap<String, Value>>,
    pub shared: Arc<BTreeMap<String, Value>>,
    pub applied_at_boot: Arc<BTreeMap<String, Value>>,
    pub machine: Option<Uuid>,
    pub version: Option<i64>,
    pub loaded_at: Option<DateTime<Utc>>,
}

impl SettingsInForce {
    pub fn restart_pending(&self) -> Vec<String> {
        restart_only_keys()
            .filter(|key| self.rows.get(*key) != self.applied_at_boot.get(*key))
            .map(str::to_owned)
            .collect()
    }

    pub fn row_list(&self) -> Vec<(String, Value)> {
        self.rows
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

fn restart_only_keys() -> impl Iterator<Item = &'static str> {
    SETTINGS_META
        .iter()
        .filter(|meta| meta.applies == SettingApplies::OnRestart)
        .map(|meta| meta.key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadCause {
    Startup,
    Reload,
    Setting { key: String, ids: Vec<i64> },
    Toggle,
}

pub trait SettingsFinish: Send + Sync {
    fn finish<'a>(
        &'a self,
        overlay: SettingsOverlay,
        rows: &'a [(String, Value)],
        cause: &'a ReloadCause,
    ) -> BoxFuture<'a, SettingsOverlay>;
}

struct Inner {
    snapshot: ArcSwap<SettingsInForce>,
    published: watch::Sender<Option<i64>>,
    finish: RwLock<Option<Arc<dyn SettingsFinish>>>,
}

#[derive(Clone)]
pub struct InForce {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for InForce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InForce")
            .field("version", &self.version())
            .finish()
    }
}

impl Default for InForce {
    fn default() -> Self {
        Self::new(FeatureToggles::default(), SettingsOverlay::default())
    }
}

impl InForce {
    pub fn new(toggles: FeatureToggles, settings: SettingsOverlay) -> Self {
        let (published, _) = watch::channel(None);
        Self {
            inner: Arc::new(Inner {
                snapshot: ArcSwap::from_pointee(SettingsInForce {
                    toggles: Arc::new(toggles),
                    settings: Arc::new(settings),
                    ..SettingsInForce::default()
                }),
                published,
                finish: RwLock::new(None),
            }),
        }
    }

    pub fn from_config(config: &crate::config::ProxyConfig) -> Self {
        Self::new(
            crate::feature_toggles::boot_feature_toggles(config),
            SettingsOverlay::default(),
        )
    }

    pub fn load(&self) -> Arc<SettingsInForce> {
        self.inner.snapshot.load_full()
    }

    pub fn toggles(&self) -> Arc<FeatureToggles> {
        self.inner.snapshot.load().toggles.clone()
    }

    pub fn settings(&self) -> Arc<SettingsOverlay> {
        self.inner.snapshot.load().settings.clone()
    }

    pub fn version(&self) -> Option<i64> {
        self.inner.snapshot.load().version
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<i64>> {
        self.inner.published.subscribe()
    }

    pub fn install_finish(&self, finish: Arc<dyn SettingsFinish>) {
        *self
            .inner
            .finish
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(finish);
    }

    pub fn same_as(&self, other: &InForce) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    pub async fn reload(
        &self,
        persist: &PersistHandle,
        cause: ReloadCause,
    ) -> Result<Option<i64>, PersistError> {
        let machine = persist.host_machine();
        let loaded = persist.load_in_force_rows(machine).await?;
        let candidate = self.build(loaded, machine, &cause).await;
        Ok(self.publish_if_newer(candidate))
    }

    async fn build(
        &self,
        loaded: InForceRows,
        machine: Option<Uuid>,
        cause: &ReloadCause,
    ) -> SettingsInForce {
        let shared: BTreeMap<String, Value> = loaded.shared.into_iter().collect();
        let mut rows = shared.clone();
        rows.extend(loaded.machine);
        let list: Vec<(String, Value)> = rows
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let overlay = apply_db_rows_to_overlay(list.clone());
        let finish = self
            .inner
            .finish
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let overlay = match finish {
            Some(finish) => finish.finish(overlay, &list, cause).await,
            None => overlay,
        };
        SettingsInForce {
            toggles: Arc::new(toggles_from_rows(loaded.toggles)),
            settings: Arc::new(overlay),
            rows: Arc::new(rows),
            shared: Arc::new(shared),
            applied_at_boot: Arc::default(),
            machine,
            version: Some(loaded.generation),
            loaded_at: Some(Utc::now()),
        }
    }

    fn publish_if_newer(&self, candidate: SettingsInForce) -> Option<i64> {
        let candidate = Arc::new(candidate);
        let mut published = None;
        self.inner.snapshot.rcu(|current| {
            if is_newer(current, &candidate) {
                let mut next = (*candidate).clone();
                next.applied_at_boot = match current.version {
                    Some(_) => current.applied_at_boot.clone(),
                    None => Arc::new(boot_values(&candidate.rows)),
                };
                published = next.version;
                Arc::new(next)
            } else {
                published = None;
                current.clone()
            }
        });
        if published.is_some() {
            self.inner.published.send_replace(published);
        }
        published
    }

    pub fn amend_derived_settings(&self, change: impl Fn(&mut SettingsOverlay)) {
        self.inner.snapshot.rcu(|current| {
            let mut next = (**current).clone();
            let mut settings = (*next.settings).clone();
            change(&mut settings);
            next.settings = Arc::new(settings);
            Arc::new(next)
        });
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set_toggles(&self, toggles: FeatureToggles) {
        self.replace(|snapshot| snapshot.toggles = Arc::new(toggles.clone()));
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set_shared_for_tests(&self, key: &str, value: Value) {
        self.replace(|snapshot| {
            let mut shared = (*snapshot.shared).clone();
            shared.insert(key.to_owned(), value.clone());
            let mut rows = (*snapshot.rows).clone();
            rows.insert(key.to_owned(), value.clone());
            snapshot.shared = Arc::new(shared);
            snapshot.rows = Arc::new(rows);
        });
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set_version_for_tests(&self, version: i64) {
        self.replace(|snapshot| snapshot.version = Some(version));
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn set_settings(&self, settings: SettingsOverlay) {
        self.replace(|snapshot| snapshot.settings = Arc::new(settings.clone()));
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn update_settings(&self, change: impl Fn(&mut SettingsOverlay)) {
        self.replace(|snapshot| {
            let mut settings = (*snapshot.settings).clone();
            change(&mut settings);
            snapshot.settings = Arc::new(settings);
        });
    }

    #[cfg(any(test, feature = "test-seams"))]
    fn replace(&self, change: impl Fn(&mut SettingsInForce)) {
        self.inner.snapshot.rcu(|current| {
            let mut next = (**current).clone();
            change(&mut next);
            Arc::new(next)
        });
        let version = self.version();
        self.inner.published.send_replace(version);
    }
}

fn is_newer(current: &SettingsInForce, candidate: &SettingsInForce) -> bool {
    match (current.version, candidate.version) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(held), Some(new)) => new > held || current.machine != candidate.machine,
    }
}

fn boot_values(rows: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    restart_only_keys()
        .filter_map(|key| rows.get(key).map(|value| (key.to_owned(), value.clone())))
        .collect()
}

pub fn toggles_from_rows(rows: Vec<(String, bool, bool)>) -> FeatureToggles {
    let mut toggles = FeatureToggles::default();
    for (key, enabled, operator_set) in rows {
        if !operator_set {
            continue;
        }
        if let Some(updated) = set_toggle_enabled(&toggles, &key, enabled) {
            toggles = updated;
        }
    }
    toggles
}

#[derive(Default)]
pub struct InForceSlot {
    slot: OnceLock<InForce>,
}

impl PersistHandle {
    pub fn attach_in_force(&self, in_force: &InForce) {
        let _already = self.memo::<InForceSlot>().slot.set(in_force.clone());
    }

    pub fn in_force(&self) -> Option<InForce> {
        self.memo::<InForceSlot>().slot.get().cloned()
    }

    pub(crate) fn loaded_in_force(&self) -> Option<Arc<SettingsInForce>> {
        let snapshot = self.in_force()?.load();
        let current = snapshot.version.is_some() && snapshot.machine == self.host_machine();
        current.then_some(snapshot)
    }
}

#[cfg(test)]
#[path = "in_force_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "in_force_db_tests.rs"]
mod db_tests;
