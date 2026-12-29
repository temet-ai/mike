use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use super::*;

fn role(status: &str, age: f64) -> WorkerRoleRow {
    WorkerRoleRow {
        role: "rerank_nightly".to_owned(),
        holder_machine: Some(Uuid::nil()),
        heartbeat_at: Some(Utc::now() - TimeDelta::seconds(age as i64)),
        heartbeat_age_secs: Some(age),
        lease_fresh: true,
        status: status.to_owned(),
        worker: Some("rerank_nightly".to_owned()),
        ..WorkerRoleRow::default()
    }
}

fn state(status: &str, age: f64) -> MikeState {
    MikeState {
        read_at: Some(Utc::now()),
        machine: Some(Uuid::nil()),
        machines: Vec::new(),
        roles: vec![role(status, age)],
        failing: crate::mike_state::cache::FailingNow::default(),
    }
}

#[test]
fn cache_subscribe_fires_on_change_not_on_equal_refresh() {
    let cache = Cache::default();
    let mut seen = cache.subscribe();
    assert!(cache.offer(state("running", 10.0)));
    assert!(seen.has_changed().unwrap_or(false));
    seen.borrow_and_update();
    assert!(!cache.offer(state("running", 40.0)));
    assert!(!seen.has_changed().unwrap_or(true));
    assert!(cache.offer(state("stopped", 70.0)));
    assert!(seen.has_changed().unwrap_or(false));
    assert_eq!(cache.current().roles[0].status, "stopped");
}

#[test]
fn roles_are_known_for_two_minutes() {
    let now = Utc::now();
    let read = |age: Option<i64>| MikeState {
        read_at: age.map(|age| now - TimeDelta::seconds(age)),
        ..state("running", 10.0)
    };
    for age in [0, 119] {
        let fresh = read(Some(age));
        assert_eq!(fresh.roles_at(now).known().map(<[_]>::len), Some(1));
    }
    for age in [Some(121), None] {
        let old = read(age);
        assert_eq!(
            old.roles_at(now),
            RolesAt::NotKnown {
                read_at: old.read_at
            }
        );
    }
}
