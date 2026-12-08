use super::{HeldRow, SessionHoldings};

#[test]
fn hold_same_revision_twice_reports_it_new_once() {
    let holdings = SessionHoldings::default();
    assert_eq!(holdings.hold("s1", &[(7, 1)]), vec![(7, 1)]);
    assert!(holdings.hold("s1", &[(7, 1)]).is_empty());
    assert!(holdings.holds("s1", 7, 1));
    assert!(!holdings.holds("s1", 7, 2));
    assert!(!holdings.holds("s2", 7, 1));
}

#[test]
fn hold_newer_revision_replaces_the_held_one() {
    let holdings = SessionHoldings::default();
    holdings.hold("s1", &[(7, 1)]);
    assert_eq!(holdings.hold("s1", &[(7, 2)]), vec![(7, 2)]);
    assert!(holdings.holds("s1", 7, 2));
    assert!(!holdings.holds("s1", 7, 1));
}

#[test]
fn forget_session_releases_only_that_session() {
    let holdings = SessionHoldings::default();
    holdings.hold("s1", &[(7, 1)]);
    holdings.hold("s2", &[(7, 1)]);
    holdings.forget("s1");
    assert!(!holdings.holds("s1", 7, 1));
    assert!(holdings.holds("s2", 7, 1));
}

#[test]
fn restore_after_restart_brings_back_clients_and_held_lessons() {
    let holdings = SessionHoldings::default();
    holdings.restore_clients(vec!["client".to_owned()]);
    holdings.apply_held_rows(vec![HeldRow {
        session: "s1".to_owned(),
        lesson_id: 9,
        revision: 3,
        carrier: None,
        held_at: chrono::Utc::now(),
    }]);
    assert!(holdings.is_client("client"));
    assert!(!holdings.is_client("s1"));
    assert!(holdings.holds("s1", 9, 3));
}

#[test]
fn restore_keeps_a_revision_held_since_startup() {
    let holdings = SessionHoldings::default();
    holdings.hold("s1", &[(9, 4)]);
    holdings.apply_held_rows(vec![HeldRow {
        session: "s1".to_owned(),
        lesson_id: 9,
        revision: 3,
        carrier: None,
        held_at: chrono::Utc::now(),
    }]);
    assert!(holdings.holds("s1", 9, 4));
}

#[test]
fn note_client_marks_the_session_while_another_reader_holds_the_lock() {
    let holdings = SessionHoldings::default();
    let reading = holdings.is_client("other");
    holdings.note_client("s1");
    assert!(!reading);
    assert!(holdings.is_client("s1"));
}

#[test]
fn note_declared_is_new_once_and_separate_from_the_lesson_route() {
    let holdings = SessionHoldings::default();
    assert!(holdings.note_declared("s1"));
    assert!(!holdings.note_declared("s1"));
    assert!(holdings.is_declared("s1"));
    assert!(!holdings.is_client("s1"));
    holdings.restore_declared(vec!["s2".to_owned()]);
    assert!(holdings.is_declared("s2"));
}

#[test]
fn note_unreachable_is_new_once_per_session() {
    let holdings = SessionHoldings::default();
    assert!(holdings.note_unreachable("s1"));
    assert!(!holdings.note_unreachable("s1"));
    assert!(holdings.note_unreachable("s2"));
}

#[test]
fn a_lesson_the_proxy_carried_is_held_only_while_the_thread_root_holds_its_block() {
    let holdings = SessionHoldings::default();
    let session = uuid::Uuid::new_v4().to_string();
    let block = "<system-reminder source=\"proxy-lessons\">\nlesson 7\n</system-reminder>";
    let Some(key) = crate::held_blocks::scan::blocks_in(block).pop() else {
        panic!("the block has a key");
    };
    let request = |thread: &str, text: &str| {
        serde_json::json!({
            "thread": {"type": thread},
            "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
        })
        .to_string()
        .into_bytes()
    };
    let carried = request("create", block);
    crate::held_blocks::observe(&session, 10, &carried, &carried);
    holdings.hold_carried(&session, &[(7, 1)], &key);
    assert!(holdings.holds(&session, 7, 1));
    for id in 11..60 {
        let next = request("continue", "more work");
        crate::held_blocks::observe(&session, id, &next, &next);
    }
    assert!(
        holdings.holds(&session, 7, 1),
        "many requests later the root still holds the lesson: no resend"
    );
    assert!(!holdings.holds(&session, 7, 2), "a new revision goes again");
    let compacted = request(
        "create",
        "This session is being continued from a previous conversation that ran out of context.",
    );
    crate::held_blocks::observe(&session, 70, &compacted, &compacted);
    assert!(
        !holdings.holds(&session, 7, 1),
        "the compaction's new root no longer holds the block: the lesson goes again"
    );
}
