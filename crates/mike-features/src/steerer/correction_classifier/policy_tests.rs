use super::acts;
use crate::actor_test_support::{remember_view, view};
use crate::session_state::SessionKind;

#[test]
fn correction_classifier_skips_print_session() {
    remember_view(view(920_001, SessionKind::Print));
    remember_view(view(920_002, SessionKind::Interactive));
    remember_view(view(920_003, SessionKind::FleetSeat));

    assert!(!acts(None, Some(920_001)));
    assert!(acts(None, Some(920_002)));
    assert!(acts(None, Some(920_003)));
}
