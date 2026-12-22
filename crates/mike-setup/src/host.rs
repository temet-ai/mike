use crate::config::ProxyConfig;
use crate::doctor::JobFacts;

pub trait Host: Send + Sync {
    fn embeds_web_ui(&self) -> bool;

    fn scheduled_jobs(&self) -> JobFacts;

    fn lesson_relations_enabled(&self, config: &ProxyConfig) -> bool;
}

pub type HostRef = &'static dyn Host;
