use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::store::persistence::state::mike_now::{MikeNowRow, WorkerRoleRow};

const A: Uuid = Uuid::from_u128(1);
const B: Uuid = Uuid::from_u128(2);

fn machine(uuid: Uuid) -> MikeNowRow {
    MikeNowRow {
        links: json!([
            {"link": "provider:codex", "condition": "answering"},
            {"link": "rerank", "condition": "unknown"},
        ]),
        dependencies: json!([
            {"dependency": "database", "scope": "", "condition": "answering"},
        ]),
        ..MikeNowRow::for_tests(uuid)
    }
}

fn role(name: &str, holder: Option<Uuid>, status: &str) -> WorkerRoleRow {
    WorkerRoleRow {
        role: name.to_owned(),
        holder_machine: holder,
        status: status.to_owned(),
        ..WorkerRoleRow::default()
    }
}

fn state() -> MikeState {
    let at = DateTime::<Utc>::UNIX_EPOCH;
    MikeState {
        read_at: Some(at),
        machine: Some(A),
        machines: vec![machine(A), machine(B)],
        roles: vec![
            role("wright_watch", Some(A), "running"),
            role("rerank_nightly", Some(B), "running"),
        ],
        failing: crate::mike_state::cache::FailingNow::default(),
    }
}

fn signal(topic: Topic, machine: Option<Uuid>, name: &str) -> Signal {
    Signal {
        topic,
        machine,
        name: name.to_owned(),
    }
}

#[test]
fn fifty_refreshes_with_new_heartbeats_notices_and_spend_change_nothing() {
    let first = state();
    let mut last = first.clone();
    for n in 1..=50 {
        let mut next = last.clone();
        let at = DateTime::<Utc>::UNIX_EPOCH + TimeDelta::seconds(30 * n);
        next.read_at = Some(at);
        for row in &mut next.machines {
            row.heartbeat_at = Some(at);
            row.last_notice_at = Some(at);
            row.spend_today_usd += 0.5;
            row.spend_today = json!({"calls": n});
            row.limiter_windows = json!([{"used": n}]);
            row.boot_id += 1;
            row.build_sha = Some(format!("sha{n}"));
            row.links[0]["detail"] = json!(format!("call {n}"));
            row.dependencies[0]["checked_at"] = json!(at);
        }
        for row in &mut next.roles {
            row.heartbeat_at = Some(at);
            row.last_useful_at = Some(at);
        }
        assert_eq!(changes(&last, &next), []);
        last = next;
    }
    assert_eq!(changes(&first, &last), []);
}

#[test]
fn each_topic_gives_its_own_signal_with_its_machine_or_role() {
    let before = state();
    let mut down = before.clone();
    down.machines[0].up = false;
    assert_eq!(
        changes(&before, &down),
        [signal(Topic::Machine, Some(A), "")]
    );

    let mut link = before.clone();
    link.machines[0].links[0]["condition"] = json!("logged_out");
    let codex = [signal(Topic::Link, Some(A), "provider:codex")];
    assert_eq!(changes(&before, &link), codex);
    assert_eq!(changes(&link, &before), codex);

    let mut credit = before.clone();
    credit.machines[1].dependencies = json!([
        {"dependency": "database", "scope": "", "condition": "answering"},
        {"dependency": "openrouter_credit", "scope": "k1", "condition": "out_of_credit"},
    ]);
    assert_eq!(
        changes(&before, &credit),
        [signal(Topic::Dependency, Some(B), "openrouter_credit:k1")]
    );

    let mut settings = before.clone();
    settings.machines[1].settings_version = Some(8);
    assert_eq!(
        changes(&before, &settings),
        [signal(Topic::Settings, None, "")]
    );
    settings.machines[0].settings_version = Some(8);
    assert_eq!(changes(&before, &settings).len(), 1);
}

#[test]
fn a_link_seen_for_the_first_time_is_a_change_only_when_it_does_not_work() {
    let before = state();
    let mut after = before.clone();
    after.machines[0].links = json!([
        {"link": "provider:codex", "condition": "answering"},
        {"link": "provider:local", "condition": "unknown"},
    ]);
    assert_eq!(changes(&before, &after), []);
    after.machines[0].links[1]["condition"] = json!("unreachable");
    assert_eq!(
        changes(&before, &after),
        [signal(Topic::Link, Some(A), "provider:local")]
    );
}

#[test]
fn a_lease_that_expires_with_time_and_a_new_holder_are_role_changes() {
    let before = state();
    let mut expired = before.clone();
    expired.roles[0].status = "lease_expired".to_owned();
    assert_eq!(
        changes(&before, &expired),
        [signal(Topic::Role, Some(A), "wright_watch")]
    );
    let mut moved = before.clone();
    moved.roles[0].holder_machine = Some(B);
    assert_eq!(
        changes(&before, &moved),
        [
            signal(Topic::Role, Some(A), "wright_watch"),
            signal(Topic::Role, Some(B), "wright_watch"),
        ]
    );
    let mut nobody = expired.clone();
    nobody.roles[1] = role("rerank_nightly", None, "held_by_nobody");
    let held_before = Facts::of(&before).roles_held(B);
    assert!(held_before.contains("rerank_nightly"));
    assert!(Facts::of(&nobody).roles_held(B).is_empty());
}

#[test]
fn a_state_that_was_never_read_gives_no_changes() {
    assert_eq!(changes(&MikeState::default(), &state()), []);
    assert_eq!(changes(&state(), &MikeState::default()), []);
}

#[test]
fn taking_one_change_leaves_the_others_to_be_seen() {
    let before = state();
    let mut after = before.clone();
    after.machines[0].up = false;
    after.machines[1].links[0]["condition"] = json!("logged_out");
    after.roles[0].status = "holder_down".to_owned();
    let (mut held, now) = (Facts::of(&before), Facts::of(&after));
    let all = held.changes(&now);
    assert_eq!(all.len(), 3);
    held.take(&now, &all[0]);
    assert_eq!(held.changes(&now), all[1..]);
    held.take(&now, &all[1]);
    held.take(&now, &all[2]);
    assert_eq!(held, now);
}
