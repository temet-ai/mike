use std::collections::BTreeSet;

use super::*;

#[test]
fn worker_names_unique_and_roles_known() {
    let names = expected_names();
    let unique: BTreeSet<&String> = names.iter().collect();
    assert_eq!(
        unique.len(),
        names.len(),
        "duplicate worker names: {names:?}"
    );
    for spec in WORKERS {
        if let Some(role) = spec.role {
            assert!(
                crate::worker_roles::spec(role.name).is_some(),
                "{} holds role {}, which is not in KNOWN_ROLES",
                spec.name,
                role.name
            );
        }
    }
    assert!(
        names
            .iter()
            .any(|name| name.starts_with(SCHEDULED_JOB_PREFIX))
    );
}
