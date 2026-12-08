use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use serde_json::Value;

use super::SettingsOverlay;
use crate::config::live::LiveConfig;
use crate::eval::bundles::{BundleCause, BundlePublisher};
use crate::mike_state::{ReloadCause, SettingsFinish};

pub type LiveConfigSlot = Arc<OnceLock<Arc<LiveConfig>>>;

pub struct OverlayFinish {
    pub publisher: Option<Arc<BundlePublisher>>,
    pub live_config: LiveConfigSlot,
}

impl SettingsFinish for OverlayFinish {
    fn finish<'a>(
        &'a self,
        mut overlay: SettingsOverlay,
        rows: &'a [(String, Value)],
        cause: &'a ReloadCause,
    ) -> BoxFuture<'a, SettingsOverlay> {
        Box::pin(async move {
            if let Some(live_config) = self.live_config.get()
                && *cause != ReloadCause::Startup
            {
                live_config.refold(rows);
            }
            if let Some(publisher) = &self.publisher {
                overlay.bundles =
                    Arc::new(publisher.resolve_ids(&overlay, bundle_cause(cause)).await);
            }
            overlay
        })
    }
}

fn bundle_cause(cause: &ReloadCause) -> BundleCause {
    match cause {
        ReloadCause::Startup => BundleCause::startup(),
        ReloadCause::Setting { key, ids } => BundleCause::setting(key, ids.clone()),
        ReloadCause::Reload | ReloadCause::Toggle => BundleCause::reload(),
    }
}
