//! Single setting values read from `config.settings`, kept per key until the
//! config listener reloads. Every write to `config.settings` fires the
//! `mike.config_changed` NOTIFY (a statement trigger), and the listener calls
//! [`PersistHandle::settings_changed`] on each one and whenever it connects
//! again, so a kept value is never older than the overlay itself. Until the
//! listener first reloads, every read goes to the database.
//!
//! The resolved settings of a machine (its `config.machine_settings` rows over
//! the shared `config.settings`) are kept the same way: `config.machine_settings`
//! fires the same NOTIFY. This process's own writes drop the kept values at
//! once, so a write is read back without waiting for the listener.

use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dashmap::DashMap;
use lru::LruCache;
use uuid::Uuid;

use super::{PersistError, PersistHandle};

const CAPACITY: usize = 1024;

struct SettingValues {
    live: AtomicBool,
    generation: AtomicU64,
    values: Mutex<LruCache<String, Option<serde_json::Value>>>,
    resolved: DashMap<Option<Uuid>, Arc<Vec<(String, serde_json::Value)>>>,
}

impl Default for SettingValues {
    fn default() -> Self {
        Self {
            live: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            values: Mutex::new(LruCache::new(
                NonZeroUsize::new(CAPACITY).unwrap_or(NonZeroUsize::MIN),
            )),
            resolved: DashMap::new(),
        }
    }
}

impl SettingValues {
    fn values(&self) -> MutexGuard<'_, LruCache<String, Option<serde_json::Value>>> {
        self.values.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub type ResolvedSettings = Vec<(String, serde_json::Value)>;

impl PersistHandle {
    /// Drops every kept setting value; the config listener calls this on each
    /// reload, which also turns the memo on.
    pub fn settings_changed(&self) {
        self.forget_settings();
        self.memo::<SettingValues>()
            .live
            .store(true, Ordering::Release);
    }

    /// Drops every kept setting value without turning the memo on; called
    /// after this process writes `config.settings` or `config.machine_settings`.
    pub fn forget_settings(&self) {
        let memo = self.memo::<SettingValues>();
        memo.generation.fetch_add(1, Ordering::AcqRel);
        memo.values().clear();
        memo.resolved.clear();
    }

    pub async fn fetch_settings_for_machine(
        &self,
        machine: Option<Uuid>,
    ) -> Result<ResolvedSettings, PersistError> {
        let memo = self.memo::<SettingValues>();
        let live = memo.live.load(Ordering::Acquire);
        if live && let Some(rows) = memo.resolved.get(&machine) {
            return Ok(rows.as_ref().clone());
        }
        let generation = memo.generation.load(Ordering::Acquire);
        let rows = self.read_resolved_settings(machine).await?;
        if live && memo.generation.load(Ordering::Acquire) == generation {
            memo.resolved.insert(machine, Arc::new(rows.clone()));
        }
        Ok(rows)
    }

    pub async fn setting_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, PersistError> {
        let memo = self.memo::<SettingValues>();
        let live = memo.live.load(Ordering::Acquire);
        if live && let Some(value) = memo.values().get(key).cloned() {
            return Ok(value);
        }
        let generation = memo.generation.load(Ordering::Acquire);
        let value = self.read_setting_value(key).await?;
        if live && memo.generation.load(Ordering::Acquire) == generation {
            memo.values().put(key.to_owned(), value.clone());
        }
        Ok(value)
    }

    async fn read_setting_value(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, PersistError> {
        crate::metrics::time_db("setting_value", async move {
            let value =
                sqlx::query_scalar!("SELECT value FROM config.settings WHERE key = $1", key)
                    .fetch_optional(&self.pool)
                    .await?;
            Ok(value)
        })
        .await
    }
}

#[cfg(test)]
#[path = "settings_memo_tests.rs"]
mod tests;
