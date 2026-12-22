use std::ops::Deref;
use std::sync::Arc;

use arc_swap::ArcSwap;
use mike_wright::wright::remedies::Owners;
use mike_wright::wright::remedies::fixtures::Env;
use tokio::sync::Mutex;

use crate::config::{FilterWriteGuard, SettingsWriteGuard};
use crate::filter::FilterConfig;
use crate::filter::service::{FilterRuleCreateInput, FilterService};
use crate::settings::service::SettingsService;
use crate::wright_host::{rule_owner, setting_owner};

pub(super) struct ServedEnv {
    env: Env,
    pub(super) settings: Arc<SettingsService>,
    pub(super) filters: Arc<FilterService>,
}

impl Deref for ServedEnv {
    type Target = Env;

    fn deref(&self) -> &Env {
        &self.env
    }
}

impl ServedEnv {
    pub(super) async fn boot() -> anyhow::Result<Self> {
        let env = Env::boot().await?;
        let persist = env.owners.persist.clone();
        let settings = SettingsService::reconcile_on_startup(
            crate::mike_state::InForce::default(),
            Arc::new(Mutex::new(SettingsWriteGuard)),
            persist.clone(),
        )
        .await?;
        let filters = FilterService::reconcile_on_startup(
            Arc::new(ArcSwap::from_pointee(FilterConfig::default())),
            Arc::new(Mutex::new(FilterWriteGuard)),
            persist.clone(),
        )
        .await?;
        let owners = Owners {
            persist: persist.clone(),
            settings: Some(setting_owner(settings.clone())),
            rules: Some(rule_owner(persist, filters.clone())),
        };
        Ok(Self {
            env: Env { owners, ..env },
            settings,
            filters,
        })
    }

    pub(super) async fn cleanup(self) -> anyhow::Result<()> {
        self.env.cleanup().await
    }

    pub(super) async fn filter_rule(&self, value: &str) -> anyhow::Result<i64> {
        let created = self
            .filters
            .create(FilterRuleCreateInput {
                kind: "text_substring".to_owned(),
                value: value.to_owned(),
                action: "append".to_owned(),
                text: Some("wright test".to_owned()),
                trigger_token: None,
                inject_text: None,
                enabled: true,
                project: None,
                style_override: false,
                title: None,
            })
            .await?;
        Ok(created.rule.id)
    }
}
