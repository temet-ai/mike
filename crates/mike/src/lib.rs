pub use mike_fleet::launch;
pub use mike_fleet::*;
pub use mike_lessons::*;
pub use mike_lessons::{
    analysis, dossier, extract, memory_cap, observability, settings, workspace,
};
pub use mike_setup::{
    claude, claude_code, db_provision, doctor, feature_presets, forward, service, setup, stack,
    tui, uninstall, user_config,
};
pub use mike_wright::wright;
pub mod api;
pub mod app;
pub mod cache_breaks;
pub mod cli;
pub mod config;
pub mod db_listener;
pub mod feature_settings;
pub mod findings;
pub(crate) mod project_reconcile;
pub mod retention_worker;
pub(crate) mod scheduled_jobs;
pub mod serve;
pub mod setup_host;
pub(crate) mod spa;
pub mod store;
pub mod wright_host;

#[cfg(test)]
mod cross_crate_tests;
