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
        last_skip: None,
        quiet_until: None,
    }
}

fn state(status: &str, age: f64) -> MikeState {
    MikeState {
        read_at: Some(Utc::now()),
        machine: Some(Uuid::nil()),
        machines: Vec::new(),
        roles: vec![role(status, age)],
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
