use super::super::{EndRule, SessionEndLabel};
use super::{apply_rules, done_v1, fleet_seat_v1, program_v1};
use crate::session_state::Launcher;
use crate::store::persistence::session_end::SessionEndFacts;

fn facts() -> SessionEndFacts {
    SessionEndFacts {
        session_id: 1,
        end_turn_id: 10,
        end_turn_closed_at: None,
        next_state: "none_session_settled".to_owned(),
        session_class: "operator".to_owned(),
        session_class_rule: "default".to_owned(),
        launcher: None,
        launched_for: None,
        aborted: false,
        interrupted: false,
        close_cause: "idle_reap".to_owned(),
        stop_reason: Some("end_turn".to_owned()),
        ended_on: "report".to_owned(),
        genuine_turns: 3,
        prior_reactions: vec![Some("accepted".to_owned()), Some("accepted".to_owned())],
        launch_seat: None,
        launch_run_id: None,
        launch_template_id: None,
        brief_path: None,
        brief_text: None,
        goal_role: None,
        all_genuine_are_brief: false,
    }
}

fn seat() -> SessionEndFacts {
    SessionEndFacts {
        session_class: "fleet_seat".to_owned(),
        session_class_rule: "launch".to_owned(),
        launch_seat: Some("code-1".to_owned()),
        launch_run_id: Some("models-2026".to_owned()),
        all_genuine_are_brief: true,
        ..facts()
    }
}

#[test]
fn fleet_seat_v1_fires_on_a_brief_only_seat_and_never_on_a_coordinator() {
    assert_eq!(
        fleet_seat_v1(&seat()).map(|v| v.label),
        Some(SessionEndLabel::FleetSeat)
    );
    let coordinator = SessionEndFacts {
        launch_seat: Some("coordinator".to_owned()),
        ..seat()
    };
    assert!(fleet_seat_v1(&coordinator).is_none());
    let typed = SessionEndFacts {
        all_genuine_are_brief: false,
        ..seat()
    };
    assert!(fleet_seat_v1(&typed).is_none());
    assert!(fleet_seat_v1(&facts()).is_none());
}

fn started_by(launcher: Launcher) -> SessionEndFacts {
    SessionEndFacts {
        launcher: Some(launcher.as_str().to_owned()),
        ..facts()
    }
}

#[test]
fn program_v1_program_started_session_is_applied_with_no_rule_enabled() {
    for launcher in [
        Launcher::TemetHerdr,
        Launcher::TemetWork,
        Launcher::AskKit,
        Launcher::MikeJob,
        Launcher::MikeFleet,
        Launcher::OtherProgram,
    ] {
        let (fired, applied) = apply_rules(&started_by(launcher), &[]);
        assert_eq!(fired, Some(EndRule::ProgramV1), "{launcher:?}");
        assert_eq!(
            applied.map(|v| (v.label, v.deterministic)),
            Some((SessionEndLabel::ProgramRun, Some(EndRule::ProgramV1))),
            "{launcher:?}"
        );
    }
}

#[test]
fn program_v1_evidence_names_the_launcher_and_its_work() {
    let review = SessionEndFacts {
        launched_for: Some(serde_json::json!({
            "issue": "temet-ai/mike#629", "stage": "review", "role": "reviewer"
        })),
        ..started_by(Launcher::TemetWork)
    };
    assert_eq!(
        program_v1(&review).map(|v| v.evidence),
        Some(
            "started by temet_work for mike#629 review (reviewer); ended_on report, stop_reason end_turn"
                .to_owned()
        )
    );
}

#[test]
fn program_v1_person_or_typed_into_spawn_is_judged_as_before() {
    for typed in [
        facts(),
        started_by(Launcher::Person),
        started_by(Launcher::MikeSpawn),
    ] {
        assert!(program_v1(&typed).is_none());
        let (fired, applied) = apply_rules(&typed, &[EndRule::ProgramV1]);
        assert_eq!(fired, Some(EndRule::DoneV1));
        assert!(applied.is_none());
    }
    let brief_only = SessionEndFacts {
        all_genuine_are_brief: true,
        ..started_by(Launcher::MikeSpawn)
    };
    assert_eq!(
        program_v1(&brief_only).map(|v| v.label),
        Some(SessionEndLabel::ProgramRun)
    );
}

#[test]
fn program_v1_fleet_seat_keeps_the_fleet_seat_label() {
    for class in ["fleet_seat", "template"] {
        let seat = SessionEndFacts {
            launcher: Some(Launcher::MikeFleet.as_str().to_owned()),
            session_class: class.to_owned(),
            ..seat()
        };
        let (fired, applied) = apply_rules(&seat, &[]);
        assert_eq!(fired, Some(EndRule::ProgramV1));
        assert_eq!(applied.map(|v| v.label), Some(SessionEndLabel::FleetSeat));
    }
}

#[test]
fn done_v1_needs_clean_projected_reactions_and_a_composed_ending() {
    assert_eq!(
        done_v1(&facts()).map(|v| v.label),
        Some(SessionEndLabel::Done)
    );
    let corrected = SessionEndFacts {
        prior_reactions: vec![Some("corrected".to_owned())],
        ..facts()
    };
    assert!(done_v1(&corrected).is_none());
    let unjudged = SessionEndFacts {
        prior_reactions: vec![None],
        ..facts()
    };
    assert!(
        done_v1(&unjudged).is_none(),
        "a NULL reaction makes the rule not fire"
    );
    assert!(
        done_v1(&SessionEndFacts {
            aborted: true,
            ..facts()
        })
        .is_none()
    );
    assert!(
        done_v1(&SessionEndFacts {
            ended_on: "promise_or_wait".to_owned(),
            ..facts()
        })
        .is_none()
    );
    assert!(
        done_v1(&SessionEndFacts {
            stop_reason: Some("tool_use".to_owned()),
            ..facts()
        })
        .is_none()
    );
    let only_turn = SessionEndFacts {
        prior_reactions: Vec::new(),
        ..facts()
    };
    assert!(
        done_v1(&only_turn).is_some(),
        "a session whose only genuine turn is E passes vacuously"
    );
}

#[test]
fn rule_fired_is_recorded_even_when_the_rule_is_not_applied() {
    let (fired, applied) = apply_rules(&seat(), &[]);
    assert_eq!(fired, Some(EndRule::FleetSeatV1));
    assert!(applied.is_none());
    let (fired, applied) = apply_rules(&seat(), &[EndRule::FleetSeatV1, EndRule::DoneV1]);
    assert_eq!(fired, Some(EndRule::FleetSeatV1));
    assert!(applied.is_some());
}

#[test]
fn apply_rules_done_v1_enabled_fires_but_never_overrides_the_model() {
    let (fired, applied) = apply_rules(&facts(), &[EndRule::FleetSeatV1, EndRule::DoneV1]);
    assert_eq!(fired, Some(EndRule::DoneV1));
    assert!(applied.is_none());
}
