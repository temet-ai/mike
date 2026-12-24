use super::*;
use crate::session_state::{LaunchedFor, Launcher};

fn view(kind: Option<SessionKind>) -> SessionView {
    SessionView {
        kind,
        ..SessionView::unknown(1)
    }
}

#[test]
fn audience_interactive_and_unknown_sessions_are_operator() {
    for kind in [
        Some(SessionKind::Interactive),
        Some(SessionKind::Unknown),
        None,
    ] {
        assert_eq!(
            of_view(Some(&view(kind)), Some("/mnt/data/projects/x")),
            SessionAudience::Operator,
            "{kind:?}"
        );
    }
}

#[test]
fn audience_stage_seat_and_program_sessions_are_unattended() {
    for kind in [
        SessionKind::Stage,
        SessionKind::FleetSeat,
        SessionKind::Template,
        SessionKind::Print,
        SessionKind::Codex,
    ] {
        assert_eq!(
            of_view(Some(&view(Some(kind))), None),
            SessionAudience::Unattended,
            "{kind:?}"
        );
    }
}

#[test]
fn audience_undecided_session_in_a_stage_folder_is_unattended() {
    let stage_cwd = "/srv/temet-proxy/.temet/worktrees/mike-604";
    assert_eq!(
        of_view(Some(&view(None)), Some(stage_cwd)),
        SessionAudience::Unattended
    );
    assert_eq!(
        of_view(Some(&view(Some(SessionKind::Unknown))), Some(stage_cwd)),
        SessionAudience::Unattended
    );
}

#[test]
fn audience_session_with_no_view_is_unattended() {
    assert_eq!(
        of_view(None, Some("/mnt/data/projects/x")),
        SessionAudience::Unattended
    );
}

#[test]
fn audience_session_mike_has_not_seen_yet_follows_its_cwd() {
    assert_eq!(
        of_seen(&Seen::NotYet, Some("/mnt/data/projects/x")),
        SessionAudience::Operator
    );
    assert_eq!(
        of_seen(
            &Seen::NotYet,
            Some("/srv/temet-proxy/.claude/worktrees/issue-604")
        ),
        SessionAudience::Unattended
    );
    assert_eq!(
        of_seen(&Seen::Unread, Some("/mnt/data/projects/x")),
        SessionAudience::Unattended
    );
}

fn launched(kind: SessionKind, launcher: Launcher, launched_for: LaunchedFor) -> SessionView {
    SessionView {
        launcher: Some(launcher),
        launched_for: Box::new(launched_for),
        ..view(Some(kind))
    }
}

fn reviewer() -> LaunchedFor {
    LaunchedFor {
        stage: Some("review".to_owned()),
        role: Some("reviewer".to_owned()),
        ..LaunchedFor::default()
    }
}

#[test]
fn audience_program_session_carries_its_stage_key() {
    for (kind, attended) in [
        (SessionKind::Stage, false),
        (SessionKind::Interactive, true),
    ] {
        assert_eq!(
            of_view(Some(&launched(kind, Launcher::TemetWork, reviewer())), None),
            SessionAudience::Stage {
                key: "temet_work:reviewer".to_owned(),
                attended
            },
            "{kind:?}"
        );
    }
}

#[test]
fn audience_session_a_person_started_carries_no_stage_key() {
    assert_eq!(
        of_view(
            Some(&launched(
                SessionKind::Interactive,
                Launcher::Person,
                reviewer()
            )),
            None
        ),
        SessionAudience::Operator
    );
}
