use super::session_class::{
    LaneSummary, LaunchFacts, SessionClassInput, kind_evidence, probe_candidate,
};
use crate::dossier::probe_point::{ObservedWork, Reason};
use crate::session_state::kind::{KindRule, SessionKind, classify};

fn launch(seat: Option<&str>, run: Option<&str>) -> LaunchFacts {
    LaunchFacts {
        launch_id: 1,
        run_id: run.map(str::to_string),
        seat: seat.map(str::to_string),
        template_id: None,
        fork: false,
    }
}

fn base() -> SessionClassInput {
    SessionClassInput {
        lanes: LaneSummary {
            primary_without_agent_id: 5,
            agent_id_requests: 0,
            workflow_agent_requests: 0,
        },
        ..SessionClassInput::default()
    }
}

fn kind_of(input: &SessionClassInput) -> (SessionKind, KindRule) {
    classify(&kind_evidence(input))
}

#[test]
fn kind_evidence_template_session_is_template_seat() {
    let input = SessionClassInput {
        is_template_session: true,
        ..base()
    };
    assert_eq!(
        kind_of(&input),
        (SessionKind::Template, KindRule::LaunchSeat)
    );
}

#[test]
fn kind_evidence_run_launch_is_fleet_seat() {
    let input = SessionClassInput {
        launches: vec![launch(Some("rust-developer-T1"), Some("run-1"))],
        ..base()
    };
    assert_eq!(
        kind_of(&input),
        (SessionKind::FleetSeat, KindRule::LaunchSeat)
    );
}

#[test]
fn kind_evidence_coordinator_launch_is_plain() {
    let input = SessionClassInput {
        launches: vec![launch(Some("coordinator"), Some("run-1"))],
        ..base()
    };
    assert_eq!(
        kind_of(&input),
        (SessionKind::Interactive, KindRule::LaunchPlain)
    );
}

#[test]
fn kind_evidence_tmp_cwd_is_print_by_path() {
    let input = SessionClassInput {
        cwd: Some("/tmp/x".to_string()),
        ..base()
    };
    assert_eq!(kind_of(&input), (SessionKind::Print, KindRule::Path));
}

#[test]
fn kind_evidence_probe_then_negative_verdict_falls_back_to_flow() {
    let matched = SessionClassInput {
        first_prompt: Some("Reply with exactly OK".to_string()),
        flow: true,
        ..base()
    };
    assert_eq!(kind_of(&matched), (SessionKind::Print, KindRule::Probe));
    let rejected = SessionClassInput {
        probe_verdict: Some(false),
        ..matched
    };
    assert_eq!(
        kind_of(&rejected),
        (SessionKind::Interactive, KindRule::ProbeRejected)
    );
}

#[test]
fn kind_evidence_agent_lanes_only_is_workflow_or_subagent() {
    let lanes = |workflow| SessionClassInput {
        lanes: LaneSummary {
            primary_without_agent_id: 0,
            agent_id_requests: 3,
            workflow_agent_requests: workflow,
        },
        ..SessionClassInput::default()
    };
    assert_eq!(kind_of(&lanes(3)), (SessionKind::Workflow, KindRule::Lane));
    assert_eq!(kind_of(&lanes(1)), (SessionKind::Subagent, KindRule::Lane));
}

#[test]
fn kind_evidence_nothing_known_is_unknown() {
    assert_eq!(kind_of(&base()), (SessionKind::Unknown, KindRule::None));
}

#[test]
fn probe_candidate_skips_seat_and_takes_regex_match() {
    let prompt = SessionClassInput {
        first_prompt: Some("Please greet me".to_string()),
        ..base()
    };
    assert_eq!(probe_candidate(&prompt), Some(Reason::RegexMatch));
    let seat = SessionClassInput {
        launches: vec![launch(Some("db-dev-T2"), Some("run-2"))],
        ..prompt
    };
    assert_eq!(probe_candidate(&seat), None);
}

fn committed() -> Option<ObservedWork> {
    Some(ObservedWork {
        commits: 2,
        ..ObservedWork::default()
    })
}

#[test]
fn kind_evidence_real_work_takes_back_a_probe_verdict() {
    let held = SessionClassInput {
        first_prompt: Some("continue".to_string()),
        probe_verdict: Some(true),
        flow: true,
        ..base()
    };
    assert_eq!(kind_of(&held), (SessionKind::Print, KindRule::JevProbe));
    for stored_rule in [KindRule::JevProbe, KindRule::Probe] {
        let worked = SessionClassInput {
            work: committed(),
            stored_rule: Some(stored_rule),
            ..held.clone()
        };
        assert_eq!(
            kind_of(&worked),
            (SessionKind::Interactive, KindRule::ProbeRejected)
        );
        assert!(KindRule::ProbeRejected.supersedes(Some(stored_rule)));
    }
}

#[test]
fn kind_evidence_real_work_without_a_probe_leaves_the_kind_alone() {
    let input = SessionClassInput {
        first_prompt: Some("continue".to_string()),
        flow: true,
        work: committed(),
        ..base()
    };
    assert_eq!(kind_of(&input), (SessionKind::Interactive, KindRule::Flow));
}

#[test]
fn kind_evidence_declared_test_is_a_probe_without_the_model() {
    let input = SessionClassInput {
        first_prompt: Some("Which folder is this?".to_string()),
        work: Some(ObservedWork {
            declared: Some("let-through-check".to_string()),
            ..ObservedWork::default()
        }),
        ..base()
    };
    assert_eq!(kind_of(&input), (SessionKind::Print, KindRule::JevProbe));
}

#[test]
fn probe_candidate_a_folder_that_names_the_program_is_not_asked_about() {
    let in_folder = |cwd: &str| SessionClassInput {
        first_prompt: Some("Reply with exactly OK".to_string()),
        cwd: Some(cwd.to_string()),
        ..base()
    };
    assert_eq!(
        probe_candidate(&in_folder("/home/a/.local/state/ask-kit/warm/cwd")),
        None
    );
    assert_eq!(
        probe_candidate(&in_folder("/work/app")),
        Some(Reason::RegexMatch)
    );
}
