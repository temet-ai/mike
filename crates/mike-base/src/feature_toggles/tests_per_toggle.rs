use super::*;

#[test]
fn decisions_defaults_off_and_applies_immediately() {
    assert!(!FeatureToggles::default().decisions);
    assert_eq!(
        get_toggle_enabled(&FeatureToggles::default(), "decisions"),
        Some(false)
    );
    let meta = TOGGLE_META.iter().find(|m| m.key == "decisions");
    assert!(
        meta.is_some_and(
            |m| m.scope == ToggleScope::Global && m.applies == ToggleApplies::Immediate
        )
    );
    let updated = set_toggle_enabled(&FeatureToggles::default(), "decisions", true);
    assert!(updated.is_some_and(|t| t.decisions));
}

#[test]
fn launch_brief_defaults_on_and_round_trips() -> anyhow::Result<()> {
    let t = FeatureToggles::default();
    assert_eq!(get_toggle_enabled(&t, "launch_brief"), Some(true));
    let meta = TOGGLE_META.iter().find(|m| m.key == "launch_brief");
    assert!(meta.is_some_and(|m| m.scope == ToggleScope::Global));
    let off = set_toggle_enabled(&t, "launch_brief", false)
        .ok_or_else(|| anyhow::anyhow!("set_toggle_enabled must return Some for launch_brief"))?;
    assert_eq!(get_toggle_enabled(&off, "launch_brief"), Some(false));
    Ok(())
}

#[test]
fn fleet_auto_start_defaults_on_and_round_trips() -> anyhow::Result<()> {
    let t = FeatureToggles::default();
    assert!(t.fleet_auto_start);
    assert_eq!(get_toggle_enabled(&t, "fleet_auto_start"), Some(true));
    let meta = TOGGLE_META.iter().find(|m| m.key == "fleet_auto_start");
    assert!(meta.is_some_and(|m| m.scope == ToggleScope::Global));
    assert!(meta.is_some_and(|m| m.applies == ToggleApplies::Immediate));
    let off = set_toggle_enabled(&t, "fleet_auto_start", false).ok_or_else(|| {
        anyhow::anyhow!("set_toggle_enabled must return Some for fleet_auto_start")
    })?;
    assert_eq!(get_toggle_enabled(&off, "fleet_auto_start"), Some(false));
    assert_eq!(get_toggle_enabled(&t, "fleet_auto_start"), Some(true));
    Ok(())
}

#[test]
fn change_record_toggles_default_off_and_round_trip() -> anyhow::Result<()> {
    for key in ["change_record", "change_record_tail"] {
        let t = FeatureToggles::default();
        assert_eq!(get_toggle_enabled(&t, key), Some(false));
        let meta = TOGGLE_META
            .iter()
            .find(|m| m.key == key)
            .ok_or_else(|| anyhow::anyhow!("{key} must be listed in TOGGLE_META"))?;
        assert_eq!(meta.scope, ToggleScope::Global);
        assert_eq!(meta.applies, ToggleApplies::Immediate);
        let on = set_toggle_enabled(&t, key, true)
            .ok_or_else(|| anyhow::anyhow!("set_toggle_enabled must know {key}"))?;
        assert_eq!(get_toggle_enabled(&on, key), Some(true));
        assert_eq!(get_toggle_enabled(&t, key), Some(false));
    }
    Ok(())
}

#[test]
fn repeated_notices_defaults_off_and_round_trips() -> anyhow::Result<()> {
    let t = FeatureToggles::default();
    assert_eq!(get_toggle_enabled(&t, "repeated_notices"), Some(false));
    let meta = TOGGLE_META
        .iter()
        .find(|m| m.key == "repeated_notices")
        .ok_or_else(|| anyhow::anyhow!("repeated_notices must be listed in TOGGLE_META"))?;
    assert_eq!(meta.scope, ToggleScope::Session);
    assert_eq!(meta.applies, ToggleApplies::NewSessions);
    let on = set_toggle_enabled(&t, "repeated_notices", true)
        .ok_or_else(|| anyhow::anyhow!("set_toggle_enabled must know repeated_notices"))?;
    assert_eq!(get_toggle_enabled(&on, "repeated_notices"), Some(true));
    let resolved = ResolvedToggles::from_overlay(&on, &crate::settings::SettingsOverlay::default());
    assert!(resolved.repeated_notices);
    Ok(())
}

#[test]
fn every_toggle_that_lets_tether_serve_defaults_on() {
    let defaults = FeatureToggles::default();
    let served: Vec<&str> = TOGGLE_META
        .iter()
        .map(|meta| meta.key)
        .filter(|key| key.starts_with("client_serves_") || *key == "mod_lesson_delivery")
        .collect();
    assert_eq!(served.len(), 11);
    for key in served {
        assert_eq!(get_toggle_enabled(&defaults, key), Some(true), "{key}");
    }
}

#[test]
fn memory_keeper_defaults_off_and_sets_apart_from_the_tether_toggle() {
    let defaults = FeatureToggles::default();
    assert_eq!(get_toggle_enabled(&defaults, "memory_keeper"), Some(false));
    let tether_off = set_toggle_enabled(&defaults, "client_serves_memory_keeper", false);
    assert!(
        tether_off
            .as_ref()
            .is_some_and(|t| !t.client_serves_memory_keeper && !t.memory_keeper)
    );
    let worker_on = set_toggle_enabled(&defaults, "memory_keeper", true);
    assert!(
        worker_on
            .as_ref()
            .is_some_and(|t| t.memory_keeper && t.client_serves_memory_keeper)
    );
}

#[test]
fn memory_keeper_client_serves_meta_is_global_immediate() {
    let meta = TOGGLE_META
        .iter()
        .find(|m| m.key == "client_serves_memory_keeper");
    assert!(
        meta.is_some_and(
            |m| m.scope == ToggleScope::Global && m.applies == ToggleApplies::Immediate
        )
    );
}

#[test]
fn seat_memory_index_defaults_off_and_sets() {
    let defaults = FeatureToggles::default();
    assert_eq!(
        get_toggle_enabled(&defaults, "seat_memory_index"),
        Some(false)
    );
    let on = set_toggle_enabled(&defaults, "seat_memory_index", true);
    assert!(on.as_ref().is_some_and(|t| t.seat_memory_index));
}
