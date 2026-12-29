mod account;
mod local;
mod nudger;
mod record;
mod refresh;
mod rows;
mod setting_rows;
mod sidecar;

pub use account::{checking_client, claude_account_row};
pub use local::probe_local;
pub use nudger::Nudger;
pub use record::record_found;
pub use refresh::{WORKER, run_pass, spawn};
pub use rows::{agy_row, claude_row, codex_row, local_url_missing_row};
pub use setting_rows::{ROLES_MARK, setting_rows};
pub use sidecar::{SidecarThrottle, note_sidecar, note_sidecar_with, sidecar_version};

#[cfg(test)]
mod account_tests;
#[cfg(test)]
#[path = "machine_state_probe.rs"]
mod machine_state_probe;
