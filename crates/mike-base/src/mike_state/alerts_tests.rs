use chrono::Utc;

use super::*;
use crate::mike_state::local::Local;

fn local_fact(id: &'static str, state: CapabilityState, affects_sessions: bool) -> Fact {
    Fact {
        id,
        label: id,
        state,
        affects_sessions,
        known: true,
        detail: String::new(),
        fix: String::new(),
        observed_at: Utc::now(),
    }
}

fn local(facts: Vec<Fact>) -> Local {
    Local {
        facts: facts.into_iter().map(|fact| (fact.id, fact)).collect(),
    }
}

#[test]
fn evaluate_is_degraded_only_for_a_session_fact() {
    let now = Utc::now();
    let quiet = local(vec![
        local_fact("persistence", CapabilityState::Active, true),
        local_fact("judge_backlog", CapabilityState::Degraded, false),
    ]);
    let alerts = evaluate(&MikeState::default(), &quiet, now);
    assert_eq!(alerts.status, OK);
    assert!(alerts.notices.iter().any(|fact| fact.id == "judge_backlog"));
    let down = local(vec![local_fact(
        "persistence",
        CapabilityState::Degraded,
        true,
    )]);
    let alerts = evaluate(&MikeState::default(), &down, now);
    assert_eq!(alerts.status, DEGRADED);
    assert_eq!(alerts.alerts[0].id, "persistence");
}

#[test]
fn evaluate_off_on_purpose_never_counts() {
    let off = local(vec![local_fact(
        "semantic_recall",
        CapabilityState::Off,
        true,
    )]);
    assert_eq!(evaluate(&MikeState::default(), &off, Utc::now()).status, OK);
}

#[test]
fn evaluate_before_any_probe_reads_database_unknown_as_a_notice() {
    let alerts = evaluate(&MikeState::default(), &Local::default(), Utc::now());
    assert_eq!(alerts.status, OK);
    assert!(
        alerts
            .notices
            .iter()
            .any(|fact| fact.id == "persistence" && !fact.known)
    );
}

#[test]
fn expired_or_unadmitted_role_is_visible_while_intentional_off_is_quiet() {
    use crate::store::persistence::state::mike_now::WorkerRoleRow;

    for status in ["lease_expired", "not_admitted", "off"] {
        let state = MikeState {
            read_at: Some(Utc::now()),
            roles: vec![WorkerRoleRow {
                role: "test".to_owned(),
                status: status.to_owned(),
                worker: Some("test".to_owned()),
                skip_detail: Some("the embedder: down; retrying".to_owned()),
                ..WorkerRoleRow::default()
            }],
            ..MikeState::default()
        };
        let facts = role_facts(&state, Utc::now());
        assert_eq!(facts.is_empty(), status == "off");
        for fact in facts {
            assert!(fact.detail.ends_with("(the embedder: down, retrying)"));
        }
    }
}

#[test]
fn old_or_missing_role_read_is_one_unknown_notice_without_statuses() {
    use crate::store::persistence::state::mike_now::WorkerRoleRow;

    let now = Utc::now();
    let old = now - chrono::TimeDelta::seconds(121);
    for (read_at, words) in [(Some(old), "last read at"), (None, "not read since")] {
        let state = MikeState {
            read_at,
            roles: vec![WorkerRoleRow {
                role: "steerer".to_owned(),
                status: "stopped".to_owned(),
                ..WorkerRoleRow::default()
            }],
            ..MikeState::default()
        };
        let notices = evaluate(&state, &Local::default(), now).notices;
        let roles: Vec<&Fact> = notices.iter().filter(|f| f.id == "worker_role").collect();
        assert_eq!(roles.len(), 1);
        assert!(!roles[0].known);
        assert!(roles[0].detail.contains(words), "{}", roles[0].detail);
        assert!(!roles[0].detail.contains("stopped"), "{}", roles[0].detail);
    }
}
