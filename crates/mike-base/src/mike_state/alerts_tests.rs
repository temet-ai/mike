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
