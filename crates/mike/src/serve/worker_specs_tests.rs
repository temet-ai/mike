use std::collections::BTreeSet;

use super::*;

const SESSION_JOB_PREFIX: &str = "session_job:";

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
fn a_role_is_run_by_session_jobs_or_by_a_lease_holder_never_by_both() {
    let jobs: Vec<_> = crate::scheduled_jobs::JOBS
        .iter()
        .filter_map(crate::scheduled_jobs::spec::spec_of)
        .chain(crate::parts::job_records())
        .collect();
    let (by_session, by_lease): (Vec<_>, Vec<_>) = WORKERS
        .iter()
        .chain(&jobs)
        .filter_map(|spec| spec.role.map(|role| (spec.name, role.name)))
        .partition(|(worker, _)| worker.starts_with(SESSION_JOB_PREFIX));
    let session_roles: BTreeSet<&str> = by_session.iter().map(|(_, role)| *role).collect();
    let lease_roles: BTreeSet<&str> = by_lease.iter().map(|(_, role)| *role).collect();
    assert_eq!(session_roles, BTreeSet::from(["steerer"]));
    for role in ["judge_worker", "session_judge", "lesson_proposer"] {
        assert!(lease_roles.contains(role), "{role} has a lease holder");
    }
    let both: Vec<_> = session_roles.intersection(&lease_roles).collect();
    assert!(
        both.is_empty(),
        "state.worker_roles judges these by session jobs although a worker takes their lease: {both:?}"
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
