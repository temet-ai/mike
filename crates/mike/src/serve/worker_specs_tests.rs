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

#[test]
fn every_known_role_is_named_by_a_worker() {
    let jobs: Vec<_> = crate::scheduled_jobs::JOBS
        .iter()
        .filter_map(crate::scheduled_jobs::spec::spec_of)
        .collect();
    let named: BTreeSet<&str> = WORKERS
        .iter()
        .chain(&jobs)
        .filter_map(|spec| spec.role.map(|role| role.name))
        .collect();
    let missing: Vec<&str> = crate::worker_roles::KNOWN_ROLES
        .iter()
        .map(|role| role.name)
        .filter(|role| *role != crate::worker_roles::EVAL.name && !named.contains(role))
        .collect();
    assert!(
        missing.is_empty(),
        "state.worker_roles reads a role no worker names as stopped: {missing:?}"
    );
}
