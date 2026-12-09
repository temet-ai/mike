use super::asks;
use crate::actor_test_support::{remember_view, view};
use crate::session_state::{KindRule, SessionKind};

#[test]
fn text_origin_skips_print_session() {
    remember_view(view(910_001, SessionKind::Print));
    remember_view(crate::session_state::actors::SessionView {
        kind_rule: Some(KindRule::EntrypointCli),
        ..view(910_002, SessionKind::Interactive)
    });
    remember_view(crate::session_state::actors::SessionView {
        kind_rule: Some(KindRule::Path),
        ..view(910_003, SessionKind::Interactive)
    });

    assert!(!asks(None, 910_001));
    assert!(asks(None, 910_002));
    assert!(!asks(None, 910_003));
}
