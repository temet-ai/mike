use std::sync::OnceLock;

use super::{Part, Toggle};
use crate::feature_toggles::meta::BASE_TOGGLES;
use crate::feature_toggles::{ToggleMeta, ToggleScope};
use crate::settings::SettingMeta;
use crate::worker_roles::RoleSpec;

pub struct Registered {
    pub settings: Vec<SettingMeta>,
    pub toggles: Vec<Toggle>,
    pub toggle_list: Vec<ToggleMeta>,
    pub roles: Vec<&'static RoleSpec>,
}

static REGISTERED: OnceLock<Registered> = OnceLock::new();
static NO_PARTS: Registered = Registered {
    settings: Vec::new(),
    toggles: Vec::new(),
    toggle_list: Vec::new(),
    roles: Vec::new(),
};

pub fn register<S>(parts: Vec<Part<S>>) {
    if REGISTERED.set(collected(parts)).is_ok() {
        crate::settings::registry::rebuild();
    }
}

pub fn registered() -> &'static Registered {
    REGISTERED.get().unwrap_or(&NO_PARTS)
}

fn collected<S>(parts: Vec<Part<S>>) -> Registered {
    let mut all = Registered {
        settings: Vec::new(),
        toggles: Vec::new(),
        toggle_list: BASE_TOGGLES.to_vec(),
        roles: Vec::new(),
    };
    for part in parts {
        let records = part.jobs.iter().flat_map(|job| job.records);
        for role in records.filter_map(|record| record.role) {
            if !all.roles.contains(&role) {
                all.roles.push(role);
            }
        }
        all.settings.extend(part.settings);
        all.toggle_list.extend(part.toggles.iter().map(listed));
        all.toggles.extend(part.toggles);
    }
    all
}

fn listed(toggle: &Toggle) -> ToggleMeta {
    ToggleMeta {
        key: toggle.key,
        scope: ToggleScope::Global,
        applies: toggle.applies,
    }
}
