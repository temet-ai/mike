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
        href: None,
        observed_at: Utc::now(),
    }
}

fn local(facts: Vec<Fact>) -> Local {
    Local {
        facts: facts.into_iter().map(|fact| (fact.id, fact)).collect(),
        ..Local::default()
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

const PAST_DUE: &str = "HTTP 403: a payment is past due";

fn machine_with_account(name: &str, condition: &str, since: Option<&str>) -> MikeNowRow {
    let link = |name: &str| {
        serde_json::json!({
            "link": name, "condition": condition, "failing_since": since,
            "detail": PAST_DUE,
        })
    };
    MikeNowRow {
        name: Some(name.to_owned()),
        links: serde_json::json!([
            link("claude_account"),
            link("claude_cli"),
            link("provider:claude")
        ]),
        ..MikeNowRow::for_tests(uuid::Uuid::new_v4())
    }
}

#[test]
fn refused_accounts_are_one_alert_that_names_each_machine_and_the_fix() {
    let mut state = MikeState {
        machines: vec![
            machine_with_account("alpha", "account_refused", Some("2026-12-27T14:56:12Z")),
            machine_with_account("beta", "account_refused", Some("2026-12-27T16:47:00Z")),
            machine_with_account("gamma", "answering", None),
        ],
        ..MikeState::default()
    };
    let alerts = evaluate(&state, &Local::default(), Utc::now());
    assert_eq!(alerts.status, DEGRADED);
    let [alert] = alerts.alerts.as_slice() else {
        panic!("one alert, got {:?}", alerts.alerts);
    };
    assert_eq!(alert.id, "claude_account");
    assert_eq!(
        alert.detail,
        format!(
            "Claude has refused the account on alpha (since 2026-12-27 14:56 UTC) and beta (since 2026-12-27 16:47 UTC). Claude's answer: {PAST_DUE}."
        )
    );
    assert!(
        alert.fix.contains("`claude auth login` on alpha and beta")
            && alert
                .fix
                .contains("[Claude's billing page](https://claude.ai/settings/billing)"),
        "{}",
        alert.fix
    );
    for machine in &mut state.machines {
        machine.up = false;
    }
    assert_eq!(evaluate(&state, &Local::default(), Utc::now()).status, OK);
}

#[test]
fn different_answers_are_whole_sentences_that_name_their_own_machines() {
    let mut machines = vec![
        machine_with_account("alpha", "account_refused", Some("2026-12-27T14:56:12Z")),
        machine_with_account("beta", "account_refused", Some("2026-12-27T16:47:00Z")),
    ];
    machines[1].links[0]["detail"] = serde_json::json!("HTTP 401: sign in again.");
    let state = MikeState {
        machines,
        ..MikeState::default()
    };
    let alerts = evaluate(&state, &Local::default(), Utc::now()).alerts;
    assert_eq!(alerts.len(), 1);
    assert_eq!(
        alerts[0].detail,
        format!(
            "Claude has refused the account on beta (since 2026-12-27 16:47 UTC). Claude's answer: HTTP 401: sign in again. Claude has refused the account on alpha (since 2026-12-27 14:56 UTC). Claude's answer: {PAST_DUE}."
        )
    );
}

#[test]
fn a_signed_out_cli_alone_is_no_account_alert() {
    let state = MikeState {
        machines: vec![machine_with_account("alpha", "logged_out", None)],
        ..MikeState::default()
    };
    assert_eq!(evaluate(&state, &Local::default(), Utc::now()).status, OK);
}
