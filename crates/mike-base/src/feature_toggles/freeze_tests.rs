use std::sync::Arc;

use uuid::Uuid;

use super::*;
use crate::feature_toggles::FeatureToggles;

#[test]
fn frozen_toggles_round_trip_keeps_values_and_version() {
    let in_force = SettingsInForce {
        toggles: Arc::new(FeatureToggles {
            reminders: true,
            weasel_intercept: false,
            ..FeatureToggles::default()
        }),
        version: Some(41),
        ..SettingsInForce::default()
    };
    let Some(row) = freeze_row(Uuid::new_v4(), Uuid::new_v4(), &in_force) else {
        panic!("a freeze row is built from any snapshot");
    };
    let Some(resolved) = resolved_of_row(&row) else {
        panic!("a freeze row reads back");
    };
    assert_eq!(resolved.version, Some(41));
    assert!(resolved.reminders);
    assert!(!resolved.weasel_intercept);
    assert_eq!(
        resolved,
        ResolvedToggles {
            version: Some(41),
            ..ResolvedToggles::from_overlay(&in_force.toggles, &in_force.settings)
        }
    );
}
