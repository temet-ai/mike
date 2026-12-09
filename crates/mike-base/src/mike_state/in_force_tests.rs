use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;

use super::*;

fn snapshot(version: i64, rows: &[(&str, serde_json::Value)]) -> SettingsInForce {
    SettingsInForce {
        rows: Arc::new(
            rows.iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect::<BTreeMap<_, _>>(),
        ),
        version: Some(version),
        ..SettingsInForce::default()
    }
}

#[test]
fn publish_if_newer_older_snapshot_finishing_last_is_dropped() {
    let in_force = InForce::default();
    assert_eq!(in_force.publish_if_newer(snapshot(7, &[])), Some(7));
    assert_eq!(in_force.publish_if_newer(snapshot(6, &[])), None);
    assert_eq!(in_force.version(), Some(7));
}

#[test]
fn publish_if_newer_same_version_is_dropped() {
    let in_force = InForce::default();
    in_force.publish_if_newer(snapshot(3, &[]));
    assert_eq!(in_force.publish_if_newer(snapshot(3, &[])), None);
}

#[tokio::test]
async fn subscribe_fires_on_each_publish() {
    let in_force = InForce::default();
    let mut seen = in_force.subscribe();
    in_force.publish_if_newer(snapshot(1, &[]));
    assert!(seen.has_changed().unwrap_or(false));
    assert_eq!(*seen.borrow_and_update(), Some(1));
    in_force.publish_if_newer(snapshot(1, &[]));
    assert!(!seen.has_changed().unwrap_or(true));
}

#[test]
fn restart_pending_lists_a_restart_only_key_changed_after_boot() {
    let in_force = InForce::default();
    in_force.publish_if_newer(snapshot(1, &[("log_format", json!("text"))]));
    assert!(in_force.load().restart_pending().is_empty());
    in_force.publish_if_newer(snapshot(2, &[("log_format", json!("json"))]));
    let now = in_force.load();
    assert_eq!(now.restart_pending(), vec!["log_format".to_owned()]);
    assert_eq!(now.applied_at_boot.get("log_format"), Some(&json!("text")));
}

#[test]
fn toggles_from_rows_ignores_rows_the_operator_never_set() {
    let toggles = toggles_from_rows(vec![
        ("memory_keeper".to_owned(), true, false),
        ("wright".to_owned(), true, true),
    ]);
    assert_eq!(
        toggles.memory_keeper,
        FeatureToggles::default().memory_keeper
    );
    assert!(toggles.wright);
}
