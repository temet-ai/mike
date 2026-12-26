use std::collections::BTreeSet;

use super::{POINTS, RETIRED, get};
use crate::settings::meta_decisions;

#[test]
fn all_general_and_fleet_settings_have_one_live_contract() {
    let expected: BTreeSet<_> = meta_decisions::POINTS
        .iter()
        .map(|p| p.point)
        .chain(meta_decisions::FLEET_POINTS.iter().map(|p| p.point))
        .collect();
    let actual: BTreeSet<_> = POINTS.iter().map(|p| p.point).collect();
    assert_eq!(expected, actual);
    assert_eq!(actual.len(), POINTS.len());
    assert!(RETIRED.iter().all(|name| get(name).is_none()));
}

#[test]
fn every_variant_has_one_owner_and_a_verifiable_outcome() {
    let mut known = BTreeSet::new();
    for p in POINTS {
        assert!(!p.variants.is_empty(), "{}", p.point);
        for v in p.variants {
            assert!(!v.is_empty() && known.insert(v), "{v}");
        }
        for field in [p.subject, p.evidence, p.consumer, p.fallback, p.metric] {
            assert!(!field.trim().is_empty(), "{}", p.point);
        }
    }
}
