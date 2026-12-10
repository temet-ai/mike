use crate::llm::provider::ProviderPolicy;
use crate::machine_state::{Capabilities, Capability, CapabilityRow, Verdict};
use crate::settings::capability_check::{is_checked_key, machine_verdict};
use crate::worker_roles::roles_needing;

pub const ROLES_MARK: &str = " | roles: ";

pub fn setting_rows(
    settings: &[(String, serde_json::Value)],
    policy: &ProviderPolicy,
    capabilities: &Capabilities,
    held_roles: &[String],
) -> Vec<CapabilityRow> {
    settings
        .iter()
        .filter(|(key, _)| is_checked_key(key))
        .filter_map(|(key, value)| {
            let verdict = machine_verdict(key, value, policy, capabilities)?;
            let (ok, reason) = match verdict {
                Verdict::Yes => (true, "can run".to_owned()),
                Verdict::No(reason) => (false, reason),
                Verdict::Unknown => return None,
            };
            let roles = roles_needing(key, held_roles).join(",");
            Some(CapabilityRow::new(
                Capability::setting(key),
                ok,
                format!("{reason}{ROLES_MARK}{roles}"),
            ))
        })
        .collect()
}
