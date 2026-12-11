use chrono::{Duration, Utc};

use super::*;
use crate::session_state::actors::policy::{DAY, PEOPLE, Policy, SEATS};
use crate::session_state::{Lifecycle, SessionKind};

const JUDGE: Policy = Policy::new("session_judge", PEOPLE).within(DAY);
const SEAT_ONLY: Policy = Policy::new("fleet_stop_check", SEATS).skipping_ended();

fn view(
    kind: Option<SessionKind>,
    lifecycle: Lifecycle,
    quiet_hours: i64,
    calls: i64,
) -> SessionView {
    SessionView {
        kind,
        lifecycle,
        last_active_at: Some(Utc::now() - Duration::hours(quiet_hours)),
        calls_24h: calls,
        ..SessionView::unknown(1)
    }
}

#[test]
fn decide_order_and_reasons() {
    let now = Utc::now();
    let all_wrong = view(Some(SessionKind::Print), Lifecycle::Ended, 48, 900);
    let off = Inputs {
        feature_on: false,
        ..Inputs::with_cap(500)
    };
    assert_eq!(
        decide(&all_wrong, &JUDGE, off, now),
        Decision::Skip(Skip::FeatureOff)
    );
    let cannot = Inputs {
        can_run: false,
        ..Inputs::with_cap(500)
    };
    assert_eq!(
        decide(&all_wrong, &JUDGE, cannot, now),
        Decision::Skip(Skip::MachineCannotRun)
    );
    let on = Inputs::with_cap(500);
    assert_eq!(
        decide(&all_wrong, &JUDGE, on, now),
        Decision::Skip(Skip::Kind)
    );
    let ended_seat = view(Some(SessionKind::FleetSeat), Lifecycle::Ended, 1, 0);
    assert_eq!(
        decide(&ended_seat, &SEAT_ONLY, on, now),
        Decision::Skip(Skip::Ended)
    );
    let old_person = view(Some(SessionKind::Interactive), Lifecycle::Ended, 30, 900);
    assert_eq!(
        decide(&old_person, &JUDGE, on, now),
        Decision::Skip(Skip::PastWindow)
    );
    let busy = view(Some(SessionKind::Interactive), Lifecycle::Active, 0, 500);
    assert_eq!(
        decide(&busy, &JUDGE, on, now),
        Decision::Skip(Skip::OverCap)
    );
    assert_eq!(decide(&busy, &JUDGE.uncounted(), on, now), Decision::Act);
    let fine = view(Some(SessionKind::Interactive), Lifecycle::Active, 0, 499);
    assert_eq!(decide(&fine, &JUDGE, on, now), Decision::Act);
}

#[test]
fn decide_unclassified_session_counts_as_unknown() {
    let now = Utc::now();
    let unclassified = view(None, Lifecycle::Idle, 1, 0);
    assert_eq!(
        decide(&unclassified, &JUDGE, Inputs::with_cap(500), now),
        Decision::Act
    );
    assert_eq!(
        decide(&unclassified, &SEAT_ONLY, Inputs::with_cap(500), now),
        Decision::Skip(Skip::Kind)
    );
}

#[test]
fn decide_stage_session_acted_on_wherever_interactive_is() {
    use crate::session_state::actors::policy::{
        EVERY_KIND, OPERATORS, PEOPLE_AND_SEATS, PEOPLE_SEATS_AND_CODEX,
    };
    let now = Utc::now();
    let stage = view(Some(SessionKind::Stage), Lifecycle::Active, 0, 0);
    for kinds in [PEOPLE, PEOPLE_AND_SEATS, PEOPLE_SEATS_AND_CODEX, EVERY_KIND] {
        assert!(kinds.contains(&SessionKind::Interactive));
        let policy = Policy::new("session_judge", kinds);
        assert_eq!(
            decide(&stage, &policy, Inputs::with_cap(500), now),
            Decision::Act
        );
    }
    let operators = Policy::new("operator_lessons", OPERATORS);
    for kind in [
        SessionKind::Stage,
        SessionKind::FleetSeat,
        SessionKind::Template,
    ] {
        let session = view(Some(kind), Lifecycle::Active, 0, 0);
        assert_eq!(
            decide(&session, &operators, Inputs::with_cap(500), now),
            Decision::Skip(Skip::Kind),
            "{kind:?}"
        );
    }
    let person = view(Some(SessionKind::Interactive), Lifecycle::Active, 0, 0);
    assert!(decide(&person, &operators, Inputs::with_cap(500), now).acts());
}

#[test]
fn decide_session_ended_inside_window_is_judged() {
    let now = Utc::now();
    let just_ended = view(Some(SessionKind::Interactive), Lifecycle::Ended, 2, 0);
    assert_eq!(
        decide(&just_ended, &JUDGE, Inputs::with_cap(500), now),
        Decision::Act
    );
}
